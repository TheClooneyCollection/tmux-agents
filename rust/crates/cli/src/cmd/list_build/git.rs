//! Git roots for pane paths, found the way `git rev-parse --show-toplevel`
//! finds them, without running git for a plain repository.
use crate::cmd::list;
use std::{
    env,
    ffi::OsStr,
    fs, io,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::Path,
};

/// The git root for a pane path: in-process for a plain repository, by git otherwise.
pub(super) fn root(path: &[u8]) -> Option<Vec<u8>> {
    discover(Path::new(OsStr::from_bytes(path))).unwrap_or_else(|| list::git_root(path))
}

/// Variables that change how git finds a repository.
fn steered() -> bool {
    const NAMES: [&[u8]; 6] = [
        b"GIT_DIR",
        b"GIT_WORK_TREE",
        b"GIT_CEILING_DIRECTORIES",
        b"GIT_DISCOVERY_ACROSS_FILESYSTEM",
        b"GIT_COMMON_DIR",
        b"GIT_OBJECT_DIRECTORY",
    ];
    env::vars_os().any(|(key, _)| {
        let key = key.as_bytes();
        key.starts_with(b"GIT_CONFIG") || key.starts_with(b"GIT_TEST_") || NAMES.contains(&key)
    })
}

/// Git's discovery walk: `Some(found)` when the answer is certain, None to ask git.
fn discover(path: &Path) -> Option<Option<Vec<u8>>> {
    // SAFETY: geteuid has no preconditions.
    let euid = unsafe { libc::geteuid() };
    if euid == 0 || steered() {
        return None;
    }
    let start = fs::canonicalize(path).ok()?;
    let device = fs::metadata(&start).ok()?.dev();
    let mut dir = start.as_path();
    loop {
        let dot = dir.join(".git");
        match fs::symlink_metadata(&dot) {
            Ok(_) => {
                let found = dir.as_os_str().as_bytes().to_vec();
                return plain(dir, &dot, euid).then_some(Some(found));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
        // A directory that may itself be a git directory (bare, or inside .git).
        if fs::symlink_metadata(dir.join("HEAD")).is_ok() {
            return None;
        }
        let Some(parent) = dir.parent() else {
            return Some(None);
        };
        // Git stops at a filesystem boundary unless told otherwise.
        if fs::metadata(parent).ok()?.dev() != device {
            return Some(None);
        }
        dir = parent;
    }
}

/// A `.git` directory git would take as is: owned by us, a valid HEAD,
/// objects and refs, and no configuration that moves the work tree.
fn plain(dir: &Path, dot: &Path, euid: u32) -> bool {
    let owned = |p: &Path| fs::metadata(p).is_ok_and(|m| m.uid() == euid);
    let is_dir = |p: &Path| fs::metadata(p).is_ok_and(|m| m.is_dir());
    let absent = |name: &str| fs::symlink_metadata(dot.join(name)).is_err();
    let head = fs::symlink_metadata(dot.join("HEAD")).is_ok_and(|m| m.is_file())
        && fs::read(dot.join("HEAD")).is_ok_and(|h| valid_head(&h));
    is_dir(dot)
        && owned(dir)
        && owned(dot)
        && head
        && is_dir(&dot.join("objects"))
        && is_dir(&dot.join("refs"))
        && absent("commondir")
        && absent("config.worktree")
        && fs::read(dot.join("config")).is_ok_and(|c| plain_config(&c))
}

fn valid_head(head: &[u8]) -> bool {
    let head = head.strip_suffix(b"\n").unwrap_or(head);
    head.starts_with(b"ref: refs/")
        || ([40, 64].contains(&head.len()) && head.iter().all(u8::is_ascii_hexdigit))
}

/// No includes, no work tree setting and not bare.
fn plain_config(config: &[u8]) -> bool {
    let text = String::from_utf8_lossy(config).to_ascii_lowercase();
    let not_bare = |line: &str| {
        let line: String = line.chars().filter(|c| !c.is_whitespace()).collect();
        !line.starts_with("bare") || line == "bare=false"
    };
    !text.contains("include") && !text.contains("worktree") && text.lines().all(not_bare)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::PathBuf, process::Command};

    fn scratch(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("ta-list-build-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(dir).unwrap()
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The in-process answer, after checking it agrees with git.
    fn same_as_git(path: &Path) -> Option<Option<Vec<u8>>> {
        let bytes = path.as_os_str().as_bytes();
        assert_eq!(root(bytes), list::git_root(bytes), "{}", path.display());
        discover(path)
    }

    #[test]
    fn roots_match_git() {
        let base = scratch("roots");
        let repo = base.join("repo");
        fs::create_dir_all(repo.join("sub/deeper")).unwrap();
        git(&repo, &["init", "-q"]);
        let found = Some(Some(repo.as_os_str().as_bytes().to_vec()));
        assert_eq!(same_as_git(&repo), found);
        assert_eq!(same_as_git(&repo.join("sub/deeper")), found);
        std::os::unix::fs::symlink(repo.join("sub"), base.join("link")).unwrap();
        assert_eq!(same_as_git(&base.join("link")), found);
        // A .git file (worktree or submodule) and the .git directory go to git.
        let linked = base.join("linked");
        fs::create_dir(&linked).unwrap();
        let gitdir = format!("gitdir: {}\n", repo.join(".git").display());
        fs::write(linked.join(".git"), gitdir).unwrap();
        assert_eq!(same_as_git(&linked), None);
        assert_eq!(same_as_git(&repo.join(".git")), None);
        let outside = base.join("plain");
        fs::create_dir(&outside).unwrap();
        same_as_git(&outside);
        assert_eq!(same_as_git(&base.join("missing")), None);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn unusual_repositories_go_to_git() {
        assert!(plain_config(b"[core]\n\tbare = false\n\tfilemode = true\n"));
        assert!(!plain_config(b"[core]\n\tbare = true\n"));
        assert!(!plain_config(b"[core]\n\tworktree = /x\n"));
        assert!(!plain_config(b"[include]\n\tpath = x\n"));
        assert!(valid_head(b"ref: refs/heads/main\n"));
        assert!(valid_head(&[b'a'; 40]));
        assert!(!valid_head(b"junk\n"));
    }
}
