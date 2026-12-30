//! Publish a complete record by renaming a private staging file.
use std::os::fd::IntoRawFd;
use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions, Permissions},
    io::{self, Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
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
    stage(path, tmp, |file| {
        file.write_all(data)?;
        if let Some(mode) = mode {
            file.set_permissions(Permissions::from_mode(mode))?;
        }
        Ok(())
    })
}
fn stage(
    path: &Path,
    tmp: Option<&Path>,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<(), ReplaceError> {
    let mut random = [0; 8];
    File::open("/dev/urandom")?.read_exact(&mut random)?;
    let mut name = OsString::from(".");
    name.push(
        path.file_name()
            .ok_or(io::ErrorKind::InvalidInput)
            .map_err(io::Error::from)?,
    );
    name.push(format!(".{:016x}", u64::from_be_bytes(random)));
    let stage = tmp.unwrap_or_else(|| path.parent().unwrap()).join(name);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&stage)
        .map_err(ReplaceError::TemporaryRecordError)?;
    let result = write(&mut file);
    // File::drop ignores delayed write errors. Check close before publishing.
    let fd = file.into_raw_fd();
    // SAFETY: ownership passed to us above, and close is called exactly once.
    let closed = if unsafe { libc::close(fd) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    };
    if let Err(error) = result.and(closed).and_then(|()| fs::rename(&stage, path)) {
        if let Err(cleanup) = fs::remove_file(stage) {
            if cleanup.kind() != io::ErrorKind::NotFound {
                return Err(cleanup.into());
            }
        }
        return Err(error.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert!(stage(&path, None, |file| {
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
