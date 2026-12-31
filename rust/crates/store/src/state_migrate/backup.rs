//! The migrate backup: one root, `<state>/tmux-agents/.pre-migrate-STAMP/`,
//! holding a byte-verified copy of every file before any is rewritten.
//! `state/`, `config/` and `queue/` mirror where each file came from. A run
//! that stops before `complete` is written is resumed into the same root,
//! and a copy already there, the original bytes, is never replaced.
use super::Roots;
use crate::atomic;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const PREFIX: &str = ".pre-migrate-";
const COMPLETE: &str = "complete";

/// An unfinished backup root to resume, else a new one for `stamp`.
pub fn open(base: &Path, stamp: &str) -> io::Result<PathBuf> {
    let mut started: Vec<PathBuf> = fs::read_dir(base)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.starts_with(PREFIX) && p.is_dir() && !p.join(COMPLETE).exists()
        })
        .collect();
    started.sort();
    if let Some(root) = started.pop() {
        return Ok(root);
    }
    let root = base.join(format!("{PREFIX}{stamp}"));
    fs::DirBuilder::new().mode_private().create(&root)?;
    Ok(root)
}

trait Private {
    fn mode_private(&mut self) -> &mut Self;
}

impl Private for fs::DirBuilder {
    fn mode_private(&mut self) -> &mut Self {
        use std::os::unix::fs::DirBuilderExt;
        self.recursive(true).mode(0o700)
    }
}

/// Where `path`'s copy goes under the backup `root`.
pub fn copy_path(root: &Path, roots: &Roots, path: &Path) -> io::Result<PathBuf> {
    let places = [
        ("state", &roots.base),
        ("config", &roots.config),
        ("queue", &roots.queue),
    ];
    for (dir, from) in places {
        if let Ok(rel) = path.strip_prefix(from) {
            return Ok(root.join(dir).join(rel));
        }
    }
    Err(io::Error::other(format!(
        "{}: outside the migrated stores",
        path.display()
    )))
}

/// Copy `path` into the backup unless its copy exists, then check the copy
/// holds the source's bytes. A copy is published only once verified.
pub fn save(root: &Path, roots: &Roots, path: &Path) -> io::Result<()> {
    let copy = copy_path(root, roots, path)?;
    let original = fs::read(path)?;
    if copy.exists() {
        return Ok(());
    }
    if let Some(dir) = copy.parent() {
        fs::DirBuilder::new().mode_private().create(dir)?;
    }
    atomic::replace(&copy, &original, None, Some(0o600)).map_err(io::Error::other)?;
    if fs::read(&copy)? != original {
        let _ = fs::remove_file(&copy);
        return Err(io::Error::other(format!(
            "{}: backup copy differs",
            path.display()
        )));
    }
    Ok(())
}

/// Mark the backup finished; a later run starts a new one.
pub fn finish(root: &Path) -> io::Result<()> {
    atomic::replace(&root.join(COMPLETE), b"1\n", None, Some(0o600)).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots(dir: &Path) -> Roots {
        Roots {
            base: dir.join("state"),
            config: dir.join("config"),
            queue: dir.join("queue"),
        }
    }

    #[test]
    fn backups_copy_verified_bytes_once_and_resume_until_complete() {
        let dir = tempfile::tempdir().unwrap();
        let r = roots(dir.path());
        fs::create_dir_all(r.base.join("s/sessions")).unwrap();
        let file = r.base.join("s/sessions/a000000000001");
        fs::write(&file, b"name=x\n").unwrap();
        let root = open(&r.base, "1").unwrap();
        save(&root, &r, &file).unwrap();
        fs::write(&file, b"changed\n").unwrap();
        save(&root, &r, &file).unwrap();
        let copy = copy_path(&root, &r, &file).unwrap();
        assert_eq!(fs::read(copy).unwrap(), b"name=x\n");
        assert_eq!(
            open(&r.base, "2").unwrap(),
            root,
            "an unfinished backup resumes"
        );
        finish(&root).unwrap();
        assert_ne!(open(&r.base, "2").unwrap(), root);
        assert!(copy_path(&root, &r, Path::new("/elsewhere")).is_err());
    }
}
