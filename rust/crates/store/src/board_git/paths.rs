//! Path resolution and document classification.
use std::{
    env,
    ffi::OsString,
    fs,
    path::{Component, Path, PathBuf},
};

/// os.path.realpath without strict mode: missing components stay as written.
pub fn realpath(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir().unwrap_or_default().join(path)
    };
    let mut pending = Vec::new();
    push_components(&mut pending, &absolute);
    let mut resolved = PathBuf::from("/");
    let mut links = 0;
    while let Some(name) = pending.pop() {
        if name == ".." {
            resolved.pop();
            continue;
        }
        let candidate = resolved.join(&name);
        match fs::read_link(&candidate) {
            Ok(target) if links < 40 => {
                links += 1;
                if target.is_absolute() {
                    resolved = PathBuf::from("/");
                }
                push_components(&mut pending, &target);
            }
            // A symlink loop is returned unresolved from here on.
            Ok(_) => return pending.iter().rev().fold(candidate, |p, n| p.join(n)),
            Err(_) => resolved = candidate,
        }
    }
    resolved
}

/// Push in reverse so the next component pops first.
fn push_components(pending: &mut Vec<OsString>, path: &Path) {
    let parts: Vec<OsString> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_owned()),
            Component::ParentDir => Some("..".into()),
            _ => None,
        })
        .collect();
    pending.extend(parts.into_iter().rev());
}

fn home() -> Option<String> {
    env::var("HOME").ok().filter(|h| !h.is_empty())
}

pub fn expand(path: &str) -> PathBuf {
    expand_with(path, home().as_deref())
}

pub(super) fn expand_with(path: &str, home: Option<&str>) -> PathBuf {
    match (path.strip_prefix('~'), home) {
        (Some(rest), Some(home)) if rest.starts_with('/') => PathBuf::from(format!("{home}{rest}")),
        _ => PathBuf::from(path),
    }
}

/// Classify a document as (`worktree` or `repo`, display path).
pub fn document(
    path: &str,
    repo: &str,
    worktree: &str,
    existing: bool,
) -> Option<(&'static str, String)> {
    let cwd = env::current_dir().unwrap_or_default();
    document_in(path, repo, worktree, existing, home().as_deref(), &cwd)
}

pub(super) fn document_in(
    path: &str,
    repo: &str,
    worktree: &str,
    existing: bool,
    home: Option<&str>,
    cwd: &Path,
) -> Option<(&'static str, String)> {
    let mut roots: Vec<(&'static str, PathBuf)> = [("worktree", worktree), ("repo", repo)]
        .into_iter()
        .filter(|(_, base)| !base.is_empty())
        .map(|(label, base)| (label, PathBuf::from(base)))
        .collect();
    if roots.is_empty() {
        roots.push(("repo", cwd.to_path_buf()));
    }
    // Strictly inside: the root itself is not one of its own parents.
    let inside = |resolved: &Path, root: &Path| {
        let rest = resolved.strip_prefix(realpath(root)).ok()?;
        (!rest.as_os_str().is_empty()).then(|| rest.to_string_lossy().into_owned())
    };
    for (_, base) in &roots {
        let absolute = base.join(expand_with(path, home));
        if existing && !absolute.is_file() {
            continue;
        }
        let resolved = realpath(&absolute);
        for (label, root) in &roots {
            if let Some(rest) = inside(&resolved, root) {
                return Some((label, rest));
            }
        }
        if let Some(rest) = home.and_then(|home| inside(&resolved, Path::new(home))) {
            return Some(("repo", format!("~/{rest}")));
        }
        return Some(("repo", resolved.to_string_lossy().into_owned()));
    }
    None
}
