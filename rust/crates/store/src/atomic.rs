//! Publish a complete record by renaming a private staging file.
use std::os::fd::IntoRawFd;
use std::{
    ffi::OsString,
    fs::{File, Permissions},
    io::{self, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
};

#[derive(Debug)]
pub enum ReplaceError {
    TemporaryRecordError(io::Error),
    Io(io::Error),
}
impl From<io::Error> for ReplaceError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
impl std::fmt::Display for ReplaceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TemporaryRecordError(e) | Self::Io(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for ReplaceError {}

/// Supply the original mode to preserve it. New private records default to 0600.
pub fn replace(
    path: &Path,
    data: &[u8],
    tmp: Option<&Path>,
    mode: Option<u32>,
) -> Result<(), ReplaceError> {
    stage(path, tmp, None, |file| {
        file.write_all(data)?;
        if let Some(mode) = mode {
            file.set_permissions(Permissions::from_mode(mode))?;
        }
        Ok(())
    })
}
/// DATA at PATH through a staging file beside it, created 0666 less the
/// umask, as a plain `open` would.
pub fn publish(path: &Path, data: &[u8]) -> io::Result<()> {
    let open = Some(Permissions::from_mode(0o666));
    stage(path, None, open, |file| file.write_all(data)).map_err(|e| match e {
        ReplaceError::TemporaryRecordError(e) | ReplaceError::Io(e) => e,
    })
}

fn stage(
    path: &Path,
    tmp: Option<&Path>,
    open: Option<Permissions>,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<(), ReplaceError> {
    let mut prefix = OsString::from(".");
    prefix.push(
        path.file_name()
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?,
    );
    prefix.push(".");
    // tempfile creates the staging file 0600 and removes it when dropped
    // unpublished.
    let mut builder = tempfile::Builder::new();
    if let Some(open) = open {
        builder.permissions(open);
    }
    let (mut file, stage) = builder
        .prefix(&prefix)
        .rand_bytes(16)
        .tempfile_in(tmp.unwrap_or_else(|| path.parent().unwrap()))
        .map_err(ReplaceError::TemporaryRecordError)?
        .into_parts();
    let result = write(&mut file);
    // File::drop ignores delayed write errors. Check close before publishing.
    let fd = file.into_raw_fd();
    // SAFETY: ownership passed to us above, and close is called exactly once.
    let closed = if unsafe { libc::close(fd) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    };
    result.and(closed)?;
    stage.persist(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn publish_or_keep_old() {
        let dir = std::env::temp_dir().join(format!("ta-replace-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir); // a killed run's leftover under a reused pid
        fs::create_dir(&dir).unwrap();
        let path = dir.join("record");
        replace(&path, b"old", None, Some(0o640)).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);
        assert!(matches!(
            replace(&path, b"", Some(&dir.join("missing")), None),
            Err(ReplaceError::TemporaryRecordError(_))
        ));
        assert!(stage(&path, None, None, |file| {
            file.write_all(b"partial")?;
            Err(io::Error::other("write failed"))
        })
        .is_err());
        assert_eq!(fs::read(&path).unwrap(), b"old");
        replace(&path, b"new", Some(&dir), Some(mode)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            mode
        );
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
