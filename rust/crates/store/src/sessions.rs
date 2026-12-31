//! Session records: `key=value` files named by agent ID under `sessions/`,
//! guarded by `.record-ID.lock`; pane accounting uses `.work-PANE.lock`.
use crate::lock;
use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{self, Write},
    os::unix::{ffi::OsStrExt, io::IntoRawFd},
    path::{Path, PathBuf},
};
use ta_core::{kv, state::Record};

fn file(dir: &Path, prefix: &[u8], name: &[u8], suffix: &[u8]) -> PathBuf {
    dir.join(OsStr::from_bytes(&[prefix, name, suffix].concat()))
}

/// Exclusive `flock` on the pane's accounting lock, waiting up to 5 seconds.
pub fn work_lock(dir: &Path, pane: &[u8]) -> io::Result<File> {
    lock::locked(&file(dir, b".work-", pane, b".lock"), true)
}

/// Exclusive `flock` on the record lock; taken after the work lock.
pub fn record_lock(dir: &Path, id: &[u8]) -> io::Result<File> {
    lock::locked(&file(dir, b".record-", id, b".lock"), true)
}

/// Parse a record like Perl `chomp; split /=/, $_, 2`: last value wins,
/// lines without `=` are skipped; a JSON object record loads too.
/// `None` when the file cannot be opened.
pub fn read(dir: &Path, id: &[u8]) -> Option<Record> {
    let raw = fs::read(file(dir, b"", id, b"")).ok()?;
    Some(kv::any_fields(&raw).into_iter().collect())
}

/// The record's bytes: `key=value` lines, or the JSON object once the state
/// is format 2.
pub fn render(record: &Record) -> Vec<u8> {
    render_as(record, crate::state_version::writes_new())
}

/// [`render`] in the format 2 layout (`json`) or the format 1 one.
pub fn render_as(record: &Record, json: bool) -> Vec<u8> {
    let old = render_old(record);
    match json {
        true => crate::convert::kv_record_bytes(&old).value,
        false => old,
    }
}

fn render_old(record: &Record) -> Vec<u8> {
    let mut out = Vec::new();
    for (key, value) in record {
        out.extend_from_slice(key);
        out.push(b'=');
        out.extend_from_slice(value);
        out.push(b'\n');
    }
    out
}

/// Where a write failed, matching the Perl statement that would `die`.
#[derive(Debug)]
pub enum WriteError {
    Open(io::Error),
    Close(io::Error),
}

/// Replace the record through `.rec-PID` in the same directory, created with
/// the process umask, then rename. Callers hold the record lock.
pub fn write(dir: &Path, id: &[u8], record: &Record) -> Result<(), WriteError> {
    let tmp = dir.join(format!(".rec-{}", std::process::id()));
    let mut out = File::create(&tmp).map_err(WriteError::Open)?;
    // Perl's buffered print reports its errors at close.
    let written = out.write_all(&render(record));
    let fd = out.into_raw_fd();
    // SAFETY: ownership passed to us above, and close is called exactly once.
    let closed = if unsafe { libc::close(fd) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    };
    written
        .and(closed)
        .and_then(|()| fs::rename(&tmp, file(dir, b"", id, b"")))
        .map_err(WriteError::Close)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn records_in_the_new_format_load_and_write_back_old() {
        let dir = std::env::temp_dir().join(format!("ta-sessions-json-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let id = "a0123456789ac";
        let old = b"name=y\nkind=claude\n";
        fs::write(dir.join(id), crate::convert::kv_record_bytes(old).value).unwrap();
        let r = read(&dir, id.as_bytes()).unwrap();
        assert_eq!(r.get(b"name".as_slice()).unwrap(), b"y");
        let name = crate::identity::record_get(&dir, id, b"name");
        assert_eq!(name.as_deref(), Some(b"y".as_slice()));
        write(&dir, id.as_bytes(), &r).unwrap();
        assert_eq!(fs::read(dir.join(id)).unwrap(), b"kind=claude\nname=y\n");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn format_two_records_render_as_json_and_read_back() {
        let mut r = Record::new();
        r.insert(b"name".to_vec(), b"x=y".to_vec());
        r.insert(b"kind".to_vec(), b"codex".to_vec());
        let json = render_as(&r, true);
        assert_eq!(json, b"{\"kind\":\"codex\",\"name\":\"x=y\"}\n");
        assert_eq!(render_as(&r, false), b"kind=codex\nname=x=y\n");
        let back: Record = kv::any_fields(&json).into_iter().collect();
        assert_eq!(back, r);
    }

    #[test]
    fn records_round_trip_sorted() {
        let dir = std::env::temp_dir().join(format!("ta-sessions-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let id = b"a0123456789ab";
        assert!(read(&dir, id).is_none());
        fs::write(
            dir.join("a0123456789ab"),
            b"name=x\nnoise\nnote=a=b\nname=y",
        )
        .unwrap();
        let mut r = read(&dir, id).unwrap();
        assert_eq!(r.get(b"name".as_slice()).unwrap(), b"y");
        assert_eq!(r.get(b"note".as_slice()).unwrap(), b"a=b");
        r.insert(b"agent_id".to_vec(), id.to_vec());
        let guard = (
            work_lock(&dir, b"%1").unwrap(),
            record_lock(&dir, id).unwrap(),
        );
        write(&dir, id, &r).unwrap();
        drop(guard);
        assert!(
            dir.join(".work-%1.lock").exists() && dir.join(".record-a0123456789ab.lock").exists()
        );
        assert_eq!(
            fs::read(dir.join("a0123456789ab")).unwrap(),
            b"agent_id=a0123456789ab\nname=y\nnote=a=b\n"
        );
        assert!(!dir.join(format!(".rec-{}", std::process::id())).exists());
        // Perl open(">") applies the umask; it does not force 0600.
        let plain = dir.join("plain");
        File::create(&plain).unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode();
        assert_eq!(mode(&dir.join("a0123456789ab")), mode(&plain));
        fs::remove_dir_all(dir).unwrap();
    }
}
