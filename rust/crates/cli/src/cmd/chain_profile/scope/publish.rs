//! `chain_profile_publish` (M151 T97e2): set `chain_active` on the root
//! record under `.record-ID.lock`, after rechecking the live root.
use super::{fail, strerror, valid};
use crate::adapters::sessions_dir;
use std::{
    collections::{hash_map::RandomState, HashSet},
    ffi::OsStr,
    fs::{self, OpenOptions},
    hash::BuildHasher,
    io::{self, Write},
    os::unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use ta_core::{config::active, state::Record};
use ta_store::sessions;

const LIVE: &str =
    "#{pane_id}\t#{@agent_id}\t#{@agent}\t#{@role}\t#{@parent}\t#{pane_dead}\t#{@shell}";
/// `.chain-XXXXXXXX`, created 0600 like File::Temp, removed unless renamed.
struct Temp(PathBuf);

impl Temp {
    fn create(dir: &Path) -> io::Result<(Self, fs::File)> {
        let chars = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_";
        loop {
            let mut n = RandomState::new().hash_one(std::process::id());
            let mut name = String::from(".chain-");
            for _ in 0..8 {
                name.push(char::from(chars[(n % 63) as usize]));
                n /= 63;
            }
            let path = dir.join(name);
            let mut open = OpenOptions::new();
            match open.write(true).create_new(true).mode(0o600).open(&path) {
                Ok(file) => return Ok((Self(path), file)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// The root record, checked under its lock before `chain_active` is set.
fn root_record(dir: &Path, id: &[u8]) -> Result<Record, ()> {
    let record = match sessions::read(dir, id) {
        Some(r) => r,
        None if dir.join(OsStr::from_bytes(id)).is_dir() => Record::new(),
        None => return fail(b"root record unavailable"),
    };
    let get = |k: &[u8]| record.get(k).map_or(&[][..], Vec::as_slice);
    let root = get(b"chain_root");
    if get(b"agent_id") != id
        || !get(b"closed").is_empty()
        || !get(b"parent").is_empty()
        || !(root.is_empty() || root == id)
    {
        return fail(b"root record is stale or closed");
    }
    Ok(record)
}

/// Recheck, after the lock wait, that exactly one live root main holds `id`.
fn live_root(id: &[u8], expected: &[u8], recorded: &[u8]) -> Result<(), ()> {
    let out = Command::new("tmux")
        .args(["list-panes", "-a", "-F", LIVE])
        .stderr(Stdio::inherit())
        .output();
    let Some(out) = out.ok().filter(|o| o.status.success()) else {
        return fail(b"cannot verify live root");
    };
    let mut seen = HashSet::new();
    let lines = ta_core::kv::lines_of(&out.stdout).map(|l| {
        let mut f: Vec<&[u8]> = l.split(|b| *b == b'\t').collect();
        f.resize(7, b"");
        f
    });
    let matches: Vec<_> = lines.filter(|f| seen.insert(f[0]) && f[1] == id).collect();
    let [f] = matches.as_slice() else {
        return fail(b"root identity is no longer live");
    };
    let main = !f[2].is_empty() && f[3] == b"main" && f[4].is_empty();
    let live = f[5] != b"1" && f[6] != b"1";
    let wanted = expected.is_empty() || f[0] == expected;
    if !(main && live && wanted && (recorded.is_empty() || recorded == f[0])) {
        return fail(b"root identity changed before publication");
    }
    Ok(())
}

/// `chain_profile_publish ID BLOB [PANE]` under `.record-ID.lock`.
pub fn publish(id: &[u8], blob: &[u8], expected: &[u8]) -> Result<(), ()> {
    if !valid(id) {
        return fail(b"invalid root ID");
    }
    active::decode(blob).or_else(|msg| fail(&msg))?;
    let dir = sessions_dir();
    let lock = dir.join(OsStr::from_bytes(&[b".record-", id, b".lock"].concat()));
    let opened = OpenOptions::new().append(true).create(true).open(&lock);
    let _lock = opened
        .and_then(|_| sessions::record_lock(&dir, id))
        .or_else(|e| match e.kind() {
            io::ErrorKind::TimedOut => fail(b"publication lock timeout"),
            _ => fail(format!("record lock: {}", strerror(&e)).as_bytes()),
        })?;
    let mut record = root_record(&dir, id)?;
    record.insert(b"chain_active".to_vec(), blob.to_vec());
    let (tmp, mut file) = Temp::create(&dir).or_else(|e| fail(strerror(&e).as_bytes()))?;
    let written = file.write_all(&sessions::render(&record));
    written.or_else(|e| fail(strerror(&e).as_bytes()))?;
    drop(file);
    let recorded = record
        .get(b"pane".as_slice())
        .map_or(&[][..], Vec::as_slice);
    live_root(id, expected, recorded)?;
    fs::rename(&tmp.0, dir.join(OsStr::from_bytes(id)))
        .or_else(|e| fail(format!("publish: {}", strerror(&e)).as_bytes()))
}
