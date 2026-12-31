//! Maildir-style publication and delivery. The caller owns the pane lock
//! throughout paste and acknowledgement.
use crate::{atomic, lock::locked};
use std::{
    fs, io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use ta_core::ids::{valid_agent_id, valid_message_id};

mod inbox;
mod migrate;
mod socket;
pub use inbox::{pending, Message};
pub use migrate::migrate;
pub use socket::{same_user, wake};

pub const META: [&str; 9] = [
    "from_id",
    "to_id",
    "from_pane",
    "from_name",
    "to_pane",
    "to_name",
    "kind",
    "queued_at",
    "message_id",
];

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg.to_owned())
}
fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// A `.meta` file's fields: one JSON object (the 4.0 format), or
/// `key=value` lines that each end in a newline. Later keys win.
pub fn meta_fields(raw: &str) -> Vec<(String, String)> {
    if let Some(fields) = ta_core::kv::json_fields(raw.as_bytes()) {
        let text = |b: Vec<u8>| String::from_utf8_lossy(&b).into_owned();
        return fields
            .into_iter()
            .map(|(k, v)| (text(k), text(v)))
            .collect();
    }
    raw.split_inclusive('\n')
        .filter_map(|line| line.strip_suffix('\n')?.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

pub fn mailbox(root: &Path, aid: &str) -> io::Result<PathBuf> {
    if !valid_agent_id(aid) {
        return Err(invalid("invalid recipient"));
    }
    let dir = root.join(aid);
    for sub in ["tmp", "new", "cur"] {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir.join(sub))?;
    }
    Ok(dir)
}

fn store(dir: &Path, stem: &str, state: &str, body: &[u8], meta: &[u8]) -> io::Result<PathBuf> {
    let tmp = dir.join("tmp");
    let dest = dir.join("new").join(format!("{stem}.{state}"));
    // A visible body always has its metadata.
    for (path, data) in [(dest.with_extension("meta"), meta), (dest.clone(), body)] {
        atomic::replace(&path, data, Some(&tmp), None).map_err(|e| match e {
            atomic::ReplaceError::TemporaryRecordError(e) | atomic::ReplaceError::Io(e) => e,
        })?;
    }
    Ok(dest)
}

/// A message's `.meta` bytes: `key=value` lines, or one JSON object in the
/// format 2 layout (`json`).
fn meta_bytes(fields: &[&str; 9], json: bool) -> Vec<u8> {
    let old: String = META
        .iter()
        .zip(fields)
        .map(|(k, v)| format!("{k}={v}\n"))
        .collect();
    match json {
        true => crate::convert::meta_record(old.as_bytes()).value,
        false => old.into_bytes(),
    }
}

pub fn publish(root: &Path, fields: &[&str; 9], body: &[u8]) -> io::Result<PathBuf> {
    let dir = mailbox(root, fields[1])?;
    let pane = fields[4].strip_prefix('%').unwrap_or(fields[4]);
    if !pane.is_empty() && !digits(pane) {
        return Err(invalid("invalid pane"));
    }
    let meta = meta_bytes(fields, crate::state_version::writes_new());
    let _lock = locked(&dir.join(".publish.lock"), true)?;
    if pane.is_empty() {
        let stem = fields[8];
        if !valid_message_id(stem) {
            return Err(invalid("invalid mailbox message id"));
        }
        if ["new", "cur"]
            .iter()
            .any(|sub| dir.join(sub).join(format!("{stem}.msg")).exists())
        {
            return Err(invalid("duplicate mailbox message id"));
        }
        return store(&dir, stem, "msg", body, &meta);
    }
    loop {
        let epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let stem = format!("{epoch}-{:06}-{pane}", std::process::id());
        if !dir.join(format!("new/{stem}.meta")).exists()
            && !dir.join(format!("cur/{stem}.msg")).exists()
        {
            return store(&dir, &stem, "msg", body, &meta);
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

pub fn transition(source: &Path, action: &str, peer: &str) -> io::Result<()> {
    let sending = source.with_extension("sending");
    let meta = source.with_extension("meta");
    match action {
        "claim" => fs::rename(source, sending),
        "release" => fs::rename(sending, source),
        "bounce" => fs::rename(source, source.with_extension("undelivered")),
        "retire" => {
            fs::remove_file(source)?;
            match fs::remove_file(meta) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                r => r,
            }
        }
        "ack" => ack(source, &sending, &meta),
        "ack-unclaimed" => ack(source, source, &meta),
        "recover" => recover(source, peer),
        _ => Err(invalid(action)),
    }
}

/// Move a delivered message and its metadata from new/ to cur/.
fn ack(source: &Path, from: &Path, meta: &Path) -> io::Result<()> {
    let parent = source
        .parent()
        .and_then(Path::parent)
        .unwrap_or(Path::new(""));
    let cur = parent.join("cur").join(
        source
            .file_name()
            .ok_or_else(|| invalid("missing filename"))?,
    );
    fs::rename(from, &cur)?;
    if meta.exists() {
        fs::rename(meta, cur.with_extension("meta"))?
    }
    Ok(())
}

/// Release every message a pane left claimed, unless it was redelivered.
fn recover(source: &Path, peer: &str) -> io::Result<()> {
    let pane = if peer.is_empty() {
        source
            .file_stem()
            .and_then(|v| v.to_str())
            .unwrap_or_default()
            .rsplit('-')
            .next()
            .unwrap()
    } else {
        peer.strip_prefix('%').unwrap_or(peer)
    };
    if !digits(pane) {
        return Err(invalid("invalid recovery pane"));
    }
    let dir = source
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    for suffix in [".sending", ".msg.sending"] {
        let end = format!("-{pane}{suffix}");
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            release_claimed(dir, &entry, end.as_bytes(), suffix)?;
        }
    }
    Ok(())
}

fn release_claimed(dir: &Path, entry: &fs::DirEntry, end: &[u8], suffix: &str) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let name = entry.file_name();
    if name.as_bytes().ends_with(end) {
        let mut stem =
            std::ffi::OsStr::from_bytes(name.as_bytes().strip_suffix(suffix.as_bytes()).unwrap())
                .to_owned();
        stem.push(".msg");
        let target = dir.join(stem);
        if !target.exists() {
            fs::rename(entry.path(), target)?
        }
    }
    Ok(())
}

/// Return the requester to record only after a successful delivery.
pub fn acknowledge<'a>(source: &Path, kind: &str, sender: &'a str) -> io::Result<Option<&'a str>> {
    transition(source, "ack", "")?;
    Ok((kind == "request" && !sender.is_empty()).then_some(sender))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_fields_read_both_formats() {
        let pairs = |v: &[(&str, &str)]| -> Vec<(String, String)> {
            v.iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        let old = "kind=ask\nfrom_name=a=b\nkind=reply\ncut=off";
        assert_eq!(
            meta_fields(old),
            pairs(&[("kind", "ask"), ("from_name", "a=b"), ("kind", "reply")])
        );
        let new = crate::convert::meta_record(old.as_bytes()).value;
        let new = String::from_utf8(new).unwrap();
        assert_eq!(
            meta_fields(&new),
            pairs(&[("from_name", "a=b"), ("kind", "reply")])
        );
    }
    use crate::registry;
    use ta_core::json::Value;
    const CHILD: &str = "a123456789abc";
    const TOKEN: &str = "m123456789abc";
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let path = Path::new("/tmp")
                .join(format!("ta-mail-{}", ta_core::ids::random_hex12().unwrap()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn fields() -> [&'static str; 9] {
        [
            "a000000000001",
            CHILD,
            "%0",
            "parent",
            "%1",
            "child",
            "request",
            "42",
            TOKEN,
        ]
    }
    #[test]
    fn format_two_meta_is_json_with_the_same_fields() {
        let fields = fields();
        let old = String::from_utf8(meta_bytes(&fields, false)).unwrap();
        let new = String::from_utf8(meta_bytes(&fields, true)).unwrap();
        assert!(new.starts_with('{') && new.ends_with("}\n"));
        let mut want = meta_fields(&old);
        want.sort();
        assert_eq!(meta_fields(&new), want);
    }
    #[test]
    fn publish_and_ack() {
        let root = Temp::new();
        let source = publish(&root.0, &fields(), b"hello\n").unwrap();
        assert_eq!(fs::read(&source).unwrap(), b"hello\n");
        assert!(fs::read_to_string(source.with_extension("meta"))
            .unwrap()
            .contains(&format!("to_id={CHILD}\n")));
        for action in ["claim", "recover", "claim", "ack"] {
            transition(&source, action, "").unwrap();
        }
        let cur = root
            .0
            .join(CHILD)
            .join("cur")
            .join(source.file_name().unwrap());
        assert_eq!(fs::read(&cur).unwrap(), b"hello\n");
        assert!(cur.with_extension("meta").is_file());
        assert!(!source.exists());
    }
    #[test]
    fn requester_only_after_successful_request() {
        let root = Temp::new();
        let dir = mailbox(&root.0, CHILD).unwrap().join("new");
        for (kind, sender, want) in [
            ("notice", "parent", None),
            ("reply", "parent", None),
            ("request", "", None),
            ("request", "parent", Some("parent")),
        ] {
            let source = dir.join("body.msg");
            fs::write(source.with_extension("sending"), b"").unwrap();
            assert_eq!(acknowledge(&source, kind, sender).unwrap(), want);
            assert!(acknowledge(&source, "request", "child").is_err());
        }
    }
    #[test]
    fn recover_for_locked_peer() {
        let root = Temp::new();
        let dir = mailbox(&root.0, CHILD).unwrap().join("new");
        for name in ["one-1.sending", "two-1.msg.sending", "other-9.sending"] {
            fs::write(dir.join(name), b"original").unwrap();
        }
        transition(&dir.join("old-9.msg"), "recover", "%1").unwrap();
        for name in ["one-1.msg", "two-1.msg", "other-9.sending"] {
            assert_eq!(fs::read(dir.join(name)).unwrap(), b"original");
        }
    }
    #[test]
    fn recover_releases_dotfiles_like_pathlib_glob() {
        // Python's Path.glob('*-1.sending') matches names with a leading dot.
        let root = Temp::new();
        let dir = mailbox(&root.0, CHILD).unwrap().join("new");
        for name in [".hidden-1.sending", "-1.sending", ".x-1.msg.sending"] {
            fs::write(dir.join(name), b"original").unwrap();
        }
        transition(&dir.join("old-1.msg"), "recover", "").unwrap();
        for name in [".hidden-1.msg", "-1.msg", ".x-1.msg"] {
            assert_eq!(fs::read(dir.join(name)).unwrap(), b"original", "{name}");
        }
    }
    #[test]
    fn locked_migration() {
        let root = Temp::new();
        let q = root.0.join("legacy");
        fs::create_dir(&q).unwrap();
        fs::write(q.join("123-456-1.sending"), b"old").unwrap();
        fs::write(
            q.join("123-456-1.meta"),
            format!("to_id={CHILD}\nto_pane=%1\n"),
        )
        .unwrap();
        let guard = locked(&q.join(".pane-1.lock"), true).unwrap();
        assert!(migrate(&q, &root.0, "").unwrap().is_empty());
        // Model a concurrent spawn retaining the same open file description until exec.
        let _inherited = guard.try_clone().unwrap();
        guard.unlock().unwrap();
        let rel = Path::new(CHILD).join("new/123-456-1.msg");
        assert_eq!(
            migrate(&q, &root.0, "").unwrap(),
            vec![("%1".to_owned(), rel.clone())]
        );
        assert_eq!(fs::read(root.0.join(rel)).unwrap(), b"old");
        assert!(migrate(&q, &root.0, "").unwrap().is_empty());
    }
    #[test]
    fn pending_reply_and_repeated_ack() {
        let root = Temp::new();
        fs::create_dir(root.0.join("registry")).unwrap();
        let mut agent: registry::Map = [("agent_id".into(), Value::String(CHILD.into()))]
            .into_iter()
            .collect();
        let mut f = fields();
        f[4] = "";
        let dir = root.0.join("mailbox");
        publish(&dir, &f, b"hello\n").unwrap();
        let msgs = pending(&root.0, &mut agent, None, None, true).unwrap();
        assert_eq!(msgs[0].text.as_deref(), Some("hello\n"));
        assert_eq!(registry::string(&agent, "msg_waiting_since").unwrap(), "42");
        assert!(pending(&root.0, &mut agent, None, Some(f[0]), false)
            .unwrap()
            .is_empty());
        assert_eq!(registry::string(&agent, "msg_waiting_since").unwrap(), "");
        assert!(pending(&root.0, &mut agent, Some(TOKEN), None, true)
            .unwrap()
            .is_empty());
        assert!(publish(&dir, &f, b"other").is_err());
    }
    #[test]
    fn same_uid_wake() {
        let root = Temp::new();
        let path = root.0.join("sock");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        wake(&format!("unix:{}", path.display())).unwrap();
        assert!(same_user(&listener.accept().unwrap().0).unwrap());
    }
}
