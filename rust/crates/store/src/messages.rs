//! Retained messages (`bin/lib.sh` `messages_dir`, `prune_messages`,
//! `store_message`; `bin/tmux_agents_core.py` `retain_message`).
//!
//! A retained message is `<dir>/<token>.txt`, created once with mode 0600
//! in a 0700 directory, and pruned 7 days after its last change.

use crate::paths::Paths;
use std::{
    ffi::CStr,
    fs::{self, DirBuilder, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use ta_core::ids::valid_message_id;

/// `find -mmin +10079`: older than 10079 whole minutes, counted in seconds.
pub const PRUNE_AGE: Duration = Duration::from_secs(10079 * 60);

/// `messages_dir`: `messages` beside the shell helpers' `sessions`.
pub fn messages_dir(paths: &Paths) -> PathBuf {
    paths.messages_dir()
}

/// `prune_messages`: `find DIR -type f -name '*.txt' -mmin +10079 -delete`.
/// A missing directory is fine. Like `find`, it walks subdirectories without
/// following links, keeps going after an error and reports the first one.
pub fn prune(dir: &Path) -> io::Result<()> {
    prune_at(dir, SystemTime::now())
}

pub fn prune_at(dir: &Path, now: SystemTime) -> io::Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    let mut first: Option<io::Error> = None;
    let mut note = |e: io::Error| {
        first.get_or_insert(e);
    };
    walk(dir, now, &mut note);
    first.map_or(Ok(()), Err)
}

fn walk(dir: &Path, now: SystemTime, note: &mut impl FnMut(io::Error)) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => return note(e),
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                note(e);
                continue;
            }
        };
        let path = entry.path();
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => {
                note(e);
                continue;
            }
        };
        let kind = meta.file_type();
        if kind.is_dir() {
            walk(&path, now, note);
        } else if kind.is_file() {
            let txt = path
                .file_name()
                .is_some_and(|n| n.as_encoded_bytes().ends_with(b".txt"));
            let old = meta
                .modified()
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .is_some_and(|age| age > PRUNE_AGE);
            if txt && old {
                if let Err(e) = fs::remove_file(&path) {
                    if e.kind() != io::ErrorKind::NotFound {
                        note(e);
                    }
                }
            }
        }
    }
}

/// Why [`retain`] refused or failed.
#[derive(Debug)]
pub enum RetainError {
    /// The token is not `m` and twelve lowercase hex digits.
    InvalidId,
    Io(io::Error),
}

/// `retain_message`: write `text` to a new `<dir>/<token>.txt`, never
/// replacing an existing file.
pub fn retain(dir: &Path, token: &str, text: &[u8]) -> Result<(), RetainError> {
    if !valid_message_id(token) {
        return Err(RetainError::InvalidId);
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dir.join(format!("{token}.txt")))
        .map_err(RetainError::Io)?;
    file.write_all(text).map_err(RetainError::Io)
}

/// `store_message`: create the directory (0700), prune it, then retain.
pub fn store(paths: &Paths, token: &str, text: &[u8]) -> Result<(), RetainError> {
    let dir = messages_dir(paths);
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(RetainError::Io)?;
    prune(&dir).map_err(RetainError::Io)?;
    retain(&dir, token, text)
}

/// C `strerror` text for an OS error, as Python's `OSError.strerror` gives it
/// (`cannot save message: File exists`).
pub fn strerror(error: &io::Error) -> String {
    match error.raw_os_error() {
        // SAFETY: strerror returns a valid NUL-terminated string for any errno;
        // it is copied before another call can reuse the buffer.
        Some(code) => unsafe { CStr::from_ptr(libc::strerror(code)) }
            .to_string_lossy()
            .into_owned(),
        None => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ta-messages-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn age(path: &Path, secs: u64) {
        let when = SystemTime::now() - Duration::from_secs(secs);
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(when)
            .unwrap();
    }

    #[test]
    fn retain_writes_once_with_private_mode() {
        let dir = scratch("retain");
        retain(&dir, "m0123456789ab", b"a\0b\n\n").unwrap();
        let path = dir.join("m0123456789ab.txt");
        assert_eq!(fs::read(&path).unwrap(), b"a\0b\n\n");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        match retain(&dir, "m0123456789ab", b"other") {
            Err(RetainError::Io(e)) => assert_eq!(strerror(&e), "File exists"),
            other => panic!("{other:?}"),
        }
        assert_eq!(fs::read(&path).unwrap(), b"a\0b\n\n");
        assert!(matches!(
            retain(&dir, "../x", b""),
            Err(RetainError::InvalidId)
        ));
        assert!(matches!(
            retain(&dir, "r0123456789ab", b""),
            Err(RetainError::InvalidId)
        ));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn prune_removes_only_old_regular_txt_files() {
        let dir = scratch("prune");
        let sub = dir.join("sub");
        fs::create_dir(&sub).unwrap();
        for name in ["old.txt", "new.txt", "old.log", ".txt"] {
            fs::write(dir.join(name), "x").unwrap();
        }
        fs::write(sub.join("deep.txt"), "x").unwrap();
        for name in ["old.txt", "old.log", ".txt"] {
            age(&dir.join(name), 7 * 86400);
        }
        age(&sub.join("deep.txt"), 7 * 86400);
        // Exactly 10079 minutes old is kept; one second more is pruned.
        fs::write(dir.join("edge.txt"), "x").unwrap();
        age(&dir.join("edge.txt"), 10079 * 60 - 5);
        symlink(dir.join("old.txt"), dir.join("link.txt")).unwrap();
        prune(&dir).unwrap();
        let mut left: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, ["edge.txt", "link.txt", "new.txt", "old.log", "sub"]);
        assert!(!sub.join("deep.txt").exists());
        prune(&dir.join("missing")).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn store_creates_a_private_directory() {
        let home = scratch("store");
        let paths = Paths::new(home.clone(), Some(home.join("state").into()), "".into());
        store(&paths, "m00000000000a", b"body").unwrap();
        let dir = messages_dir(&paths);
        assert_eq!(dir, home.join("state/tmux-agents/default/messages"));
        assert_eq!(fs::read(dir.join("m00000000000a.txt")).unwrap(), b"body");
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        fs::remove_dir_all(home).unwrap();
    }
}
