//! Maildir-style publication and delivery. The caller owns the pane lock
//! throughout paste and acknowledgement.
use crate::{
    atomic,
    lock::locked,
    registry::{self, Map},
};
use std::{
    fs, io,
    os::unix::{fs::DirBuilderExt, io::AsRawFd, net::UnixStream},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use ta_core::{
    ids::{valid_agent_id, valid_message_id},
    json::Value,
};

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

pub fn publish(root: &Path, fields: &[&str; 9], body: &[u8]) -> io::Result<PathBuf> {
    let dir = mailbox(root, fields[1])?;
    let pane = fields[4].strip_prefix('%').unwrap_or(fields[4]);
    if !pane.is_empty() && !digits(pane) {
        return Err(invalid("invalid pane"));
    }
    let meta: String = META
        .iter()
        .zip(fields)
        .map(|(k, v)| format!("{k}={v}\n"))
        .collect();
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
        return store(&dir, stem, "msg", body, meta.as_bytes());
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
            return store(&dir, &stem, "msg", body, meta.as_bytes());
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
        "ack" | "ack-unclaimed" => {
            let parent = source
                .parent()
                .and_then(Path::parent)
                .unwrap_or(Path::new(""));
            let cur = parent.join("cur").join(
                source
                    .file_name()
                    .ok_or_else(|| invalid("missing filename"))?,
            );
            fs::rename(if action == "ack" { &sending } else { source }, &cur)?;
            if meta.exists() {
                fs::rename(meta, cur.with_extension("meta"))?
            }
            Ok(())
        }
        "recover" => {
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
                    use std::os::unix::ffi::OsStrExt;
                    let name = entry.file_name();
                    if name.as_bytes().ends_with(end.as_bytes()) {
                        let mut stem = std::ffi::OsStr::from_bytes(
                            name.as_bytes().strip_suffix(suffix.as_bytes()).unwrap(),
                        )
                        .to_owned();
                        stem.push(".msg");
                        let target = dir.join(stem);
                        if !target.exists() {
                            fs::rename(entry.path(), target)?
                        }
                    }
                }
            }
            Ok(())
        }
        _ => Err(invalid(action)),
    }
}

/// Return the requester to record only after a successful delivery.
pub fn acknowledge<'a>(source: &Path, kind: &str, sender: &'a str) -> io::Result<Option<&'a str>> {
    transition(source, "ack", "")?;
    Ok((kind == "request" && !sender.is_empty()).then_some(sender))
}

fn migrate_one(path: &Path, root: &Path, held: &str) -> io::Result<Option<(String, PathBuf)>> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let Some((stem, state)) = ["msg.sending", "sending", "msg", "undelivered"]
        .into_iter()
        .find_map(|state| {
            name.strip_suffix(&format!(".{state}"))
                .filter(|s| !s.is_empty())
                .map(|s| (s, state))
        })
    else {
        return Ok(None);
    };
    let meta = path.with_file_name(format!("{stem}.meta"));
    if !stem
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        || !path.is_file()
        || !meta.is_file()
    {
        return Ok(None);
    }
    let raw = fs::read(&meta)?;
    let field = |key: &[u8]| {
        raw.split(|b| matches!(b, b'\r' | b'\n'))
            .rev()
            .find_map(|line| line.strip_prefix(key))
            .and_then(|b| std::str::from_utf8(b).ok())
            .unwrap_or("")
    };
    let aid = field(b"to_id=");
    if !valid_agent_id(aid) {
        return Ok(None);
    }
    let pane = field(b"to_pane=")
        .strip_prefix('%')
        .filter(|s| digits(s))
        .or_else(|| stem.rsplit_once('-').map(|(_, s)| s).filter(|s| digits(s)))
        .unwrap_or("");
    if pane.is_empty() && state != "undelivered" {
        return Ok(None);
    }
    let peer = format!("%{pane}");
    let _pane = if !pane.is_empty() && held != peer {
        Some(locked(
            &path.with_file_name(format!(".pane-{pane}.lock")),
            false,
        )?)
    } else {
        None
    };
    if !path.is_file() || fs::read(&meta)? != raw {
        return Ok(None);
    }
    let dir = mailbox(root, aid)?;
    let state = if state.ends_with("sending") {
        "msg"
    } else {
        state
    };
    let relative = Path::new(aid).join(format!("new/{stem}.{state}"));
    let dest = root.join(&relative);
    let body = fs::read(path)?;
    let _publish = locked(&dir.join(".publish.lock"), true)?;
    if dir.join(format!("cur/{stem}.msg")).exists() {
        return Ok(None);
    }
    for suffix in ["msg", "sending", "msg.sending", "undelivered"] {
        let other = dest.with_file_name(format!("{stem}.{suffix}"));
        if other.exists() && (other != dest || fs::read(other)? != body) {
            return Ok(None);
        }
    }
    let side = dest.with_extension("meta");
    if side.exists() && fs::read(side)? != raw {
        return Ok(None);
    }
    if !dest.exists() {
        store(&dir, stem, state, &body, &raw)?;
    }
    fs::remove_file(path)?;
    fs::remove_file(meta)?;
    Ok((state == "msg").then_some((peer, relative)))
}

pub fn migrate(queue: &Path, root: &Path, held: &str) -> io::Result<Vec<(String, PathBuf)>> {
    let _import = locked(&queue.join(".import.lock"), true)?;
    let mut files = fs::read_dir(queue)?
        .map(|e| e.map(|e| e.path()))
        .collect::<io::Result<Vec<_>>>()?;
    files.sort();
    let mut rows = Vec::new();
    for path in files {
        match migrate_one(&path, root, held) {
            Ok(Some(row)) => rows.push(row),
            Err(e) if e.kind() != io::ErrorKind::WouldBlock => {
                eprintln!("tmux-ask: cannot import {}: {e}", path.display())
            }
            _ => (),
        }
    }
    Ok(rows)
}

/// Verify the connected process, independent of the socket file's owner.
pub fn same_user(conn: &UnixStream) -> io::Result<bool> {
    #[cfg(target_os = "linux")]
    {
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = std::mem::size_of_val(&cred) as libc::socklen_t;
        // SAFETY: the socket is borrowed and cred is the indicated size.
        unsafe {
            if libc::getsockopt(
                conn.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&mut cred as *mut libc::ucred).cast(),
                &mut len,
            ) != 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(cred.uid == libc::getuid())
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let (mut uid, mut gid) = (0, 0);
        // SAFETY: both output pointers are valid and the stream owns the fd.
        unsafe {
            Ok(
                libc::getpeereid(conn.as_raw_fd(), &mut uid, &mut gid) == 0
                    && uid == libc::getuid(),
            )
        }
    }
}

pub fn wake(address: &str) -> io::Result<()> {
    use std::os::fd::FromRawFd;
    let path = address
        .strip_prefix("unix:")
        .ok_or_else(|| invalid("invalid address"))?;
    // SAFETY: sockaddr_un is a plain C struct. Reserve the final NUL.
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    if path.len() >= addr.sun_path.len() || path.contains('\0') {
        return Err(invalid("invalid socket path"));
    }
    addr.sun_family = libc::AF_UNIX as _;
    for (dst, b) in addr.sun_path.iter_mut().zip(path.bytes()) {
        *dst = b as _;
    }
    let len = std::mem::size_of_val(&addr) as libc::socklen_t;
    #[cfg(target_os = "macos")]
    {
        addr.sun_len = len as u8;
    }
    // SAFETY: transfer the new fd exactly once, and borrow the initialized
    // address and poll descriptor only for the duration of each call.
    let client = unsafe {
        let fd = libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let stream = UnixStream::from_raw_fd(fd);
        stream.set_nonblocking(true)?;
        if libc::connect(fd, (&addr as *const libc::sockaddr_un).cast(), len) != 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() != Some(libc::EINPROGRESS) {
                return Err(e);
            }
            let mut poll = libc::pollfd {
                fd,
                events: libc::POLLOUT,
                revents: 0,
            };
            match libc::poll(&mut poll, 1, 1000) {
                -1 => return Err(io::Error::last_os_error()),
                0 => return Err(io::ErrorKind::TimedOut.into()),
                _ => {
                    if let Some(e) = stream.take_error()? {
                        return Err(e);
                    }
                }
            }
        }
        stream
    };
    if !same_user(&client)? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "wrong socket owner",
        ));
    }
    Ok(())
}

#[derive(Debug)]
pub struct Message {
    pub id: String,
    pub kind: String,
    pub sender: String,
    pub from_id: String,
    pub queued_at: i64,
    pub text: Option<String>,
}

/// Caller holds the registry lock. A reply consumes the first request from
/// that sender, even if there are several requests in the inbox.
pub fn pending(
    root: &Path,
    agent: &mut Map,
    ack: Option<&str>,
    reply_to: Option<&str>,
    read: bool,
) -> registry::Result<Vec<Message>> {
    let aid = registry::string(agent, "agent_id")?.to_owned();
    let dir = mailbox(&root.join("mailbox"), &aid)?;
    let _lock = locked(&dir.join(".publish.lock"), true)?;
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir.join("new"))? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('m') && name.ends_with(".msg") {
            paths.push((entry.path().metadata()?.modified()?, entry.path()));
        }
    }
    paths.sort_by_key(|(time, _)| *time);
    let mut messages = Vec::new();
    for (_, path) in paths {
        let raw = fs::read_to_string(path.with_extension("meta"))?;
        let meta = raw
            .lines()
            .map(|line| {
                line.split_once('=')
                    .ok_or_else(|| invalid("invalid metadata"))
            })
            .collect::<io::Result<std::collections::HashMap<_, _>>>()?;
        let field = |k: &str| {
            meta.get(k)
                .map(|s| s.to_string())
                .ok_or_else(|| invalid("missing metadata"))
        };
        messages.push(Message {
            id: path.file_stem().unwrap().to_string_lossy().into_owned(),
            kind: field("kind")?,
            sender: field("from_name")?,
            from_id: field("from_id")?,
            queued_at: field("queued_at")?
                .trim()
                .parse()
                .map_err(|_| invalid("invalid queued_at"))?,
            text: if read {
                Some(fs::read_to_string(&path)?)
            } else {
                None
            },
        });
    }
    let ack = match reply_to.filter(|s| !s.is_empty()) {
        Some(sender) => messages
            .iter()
            .find(|m| m.kind == "request" && m.from_id == sender)
            .map(|m| m.id.clone()),
        None => ack.filter(|s| !s.is_empty()).map(str::to_owned),
    };
    if let Some(id) = ack {
        if !valid_message_id(&id) {
            return Err(invalid("invalid message ID").into());
        }
        let path = dir.join(format!("new/{id}.msg"));
        if path.exists() {
            transition(&path, "ack-unclaimed", "")?
        } else if !dir.join(format!("cur/{id}.msg")).exists() {
            return Err(invalid("unknown message ID").into());
        }
        messages.retain(|m| m.id != id);
    }
    let waiting = messages
        .first()
        .map(|m| m.queued_at.to_string())
        .unwrap_or_default();
    if registry::string(agent, "msg_waiting_since").ok() != Some(&waiting) {
        registry::put(agent, "msg_waiting_since", Value::String(waiting));
        atomic::replace(
            &root.join(format!("registry/{aid}.json")),
            registry::dumps(agent).as_bytes(),
            None,
            None,
        )?;
    }
    Ok(messages)
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let mut agent = vec![("agent_id".into(), Value::String(CHILD.into()))];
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
