//! `tmux-agents run` up to raw passthrough (`bin/tmux-agents-run` `run`,
//! `resize`, `restore_tty` and the pty half of `relay`). [`Hooks`] is the
//! seam the socket half (snapshots, streams, mailbox injection) plugs into.

mod relay;
mod sys;
#[cfg(test)]
mod tests;

pub use relay::{relay, resize, session, Hooks, Io};
use std::{
    env,
    ffi::OsString,
    fmt, fs, io,
    io::Write,
    os::unix::net::UnixListener,
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
pub(crate) use sys::fd;
pub use sys::{
    exit_code, isatty, restore_tty, select, set_winsize, setraw, spawn, winsize, Child, Winsize,
};
use ta_core::{ids, json::Value};
use ta_store::{
    atomic, lock,
    paths::{self, Paths},
    registry::{self as reg, get, put, Map, Panes, Probe, Records, Snap},
};

/// Python's `ValueError` and `OSError` in `run`, plus registry errors.
#[derive(Debug)]
pub enum Error {
    Value(String),
    Io(io::Error),
}
impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
impl From<reg::Error> for Error {
    fn from(error: reg::Error) -> Self {
        match error {
            reg::Error::Io(e) => Self::Io(e),
            reg::Error::Tmux(msg) => Self::Value(msg),
            reg::Error::Decline => Self::Value("invalid registry data".into()),
        }
    }
}
impl From<atomic::ReplaceError> for Error {
    fn from(error: atomic::ReplaceError) -> Self {
        reg::Error::from(error).into()
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Value(message) => f.write_str(message),
            Self::Io(e) => f.write_str(&errno_text(e)),
        }
    }
}
pub type Result<T> = std::result::Result<T, Error>;

/// Python's `str(OSError)` without a filename.
pub fn errno_text(error: &io::Error) -> String {
    let Some(n) = error.raw_os_error() else {
        return error.to_string();
    };
    let text = error.to_string();
    let text = text.split(" (os error").next().unwrap_or("");
    format!("[Errno {n}] {text}")
}

/// `Path(argv[0]).name` and the name the wrapper registers under.
pub fn agent_name(env_name: Option<&str>, argv0: &str) -> Result<(String, String)> {
    let kind = match Path::new(argv0).components().next_back() {
        Some(Component::Normal(s)) => s.to_str().unwrap_or("").to_owned(),
        Some(Component::ParentDir) => "..".to_owned(),
        _ => String::new(),
    };
    let name = env_name.filter(|n| !n.is_empty()).unwrap_or(&kind);
    let valid = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._~-".contains(&b));
    if !valid {
        return Err(Error::Value("invalid agent name".into()));
    }
    let name = name.to_owned();
    Ok((kind, name))
}

fn field<'a>(record: &'a Map, key: &str) -> &'a str {
    match get(record, key) {
        Some(Value::String(s)) => s,
        _ => "",
    }
}

/// A live wrapper registration and its bound, listening socket.
pub struct Registration {
    pub record: Map,
    pub socket: PathBuf,
    pub listener: UnixListener,
}

/// The snapshot and `core.registrations(..., name, peers, listener, kind)`
/// call `run` makes, both under `registry/.lock`.
pub fn register(
    registry: &Path,
    panes: Option<&mut dyn Panes>,
    name: &str,
    peers: &[&str],
    kind: &str,
) -> Result<Registration> {
    let _guard = lock::locked(&registry.join(".lock"), true)?;
    let records = match panes {
        Some(panes) => {
            let snap = Snap {
                held: true,
                ..Snap::default()
            };
            reg::snapshot(registry, panes, &snap)?.1
        }
        None => Records::new(),
    };
    let live = reg::registrations(registry, &records, &Probe::system())?;
    let previous = previous(registry, name)?;
    if live.iter().any(|r| field(r, "name") == name) {
        return Err(Error::Value("name already live".into()));
    }
    let links = links(&live, peers)?;
    let id = match previous {
        Some(id) => id,
        None => format!("a{}", ids::random_hex12()?),
    };
    let socket = paths::socket_dir()?.join(format!("{id}.sock"));
    remove(&socket)?;
    let listener = UnixListener::bind(&socket)?;
    let record = record(&id, name, links, kind, &socket)?;
    let path = registry.join(format!("{id}.json"));
    reg::write_record(&path, &record)?;
    Ok(Registration {
        record,
        socket,
        listener,
    })
}

/// Each configured peer must name exactly one live agent.
fn links(live: &[Map], peers: &[&str]) -> Result<Vec<Value>> {
    let mut links = vec![];
    for peer in peers {
        let mut matches = live.iter().filter(|r| field(r, "name") == *peer);
        match (matches.next(), matches.next()) {
            (Some(r), None) => links.push(Value::String(field(r, "agent_id").into())),
            _ => {
                let message = format!("missing or ambiguous configured peer: {peer}");
                return Err(Error::Value(message));
            }
        }
    }
    Ok(links)
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The last offline direct record with this name, in directory order.
fn previous(registry: &Path, name: &str) -> Result<Option<String>> {
    let mut previous = None;
    for entry in fs::read_dir(registry)? {
        let path = entry?.path();
        let file = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let Some(stem) = file
            .strip_suffix(".json")
            .filter(|s| ids::valid_agent_id(s))
        else {
            continue;
        };
        let record = reg::read_record(&path)?;
        let address = field(&record, "address");
        if (address.starts_with("unix:") || address == format!("mailbox:{stem}"))
            && !get(&record, "alive").is_some_and(reg::flag)
            && field(&record, "name") == name
        {
            previous = Some(field(&record, "agent_id").to_owned());
        }
    }
    Ok(previous)
}

fn record(id: &str, name: &str, peers: Vec<Value>, kind: &str, socket: &Path) -> Result<Map> {
    let text = |s: &str| Value::String(s.to_owned());
    let cwd = env::current_dir()?;
    let cwd = cwd
        .to_str()
        .ok_or_else(|| Error::Value("expected a UTF-8 path".into()))?;
    let socket = socket
        .to_str()
        .ok_or_else(|| Error::Value("expected a UTF-8 path".into()))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let started = now.map_or(0, |d| d.as_secs()).to_string();
    let mut record = Map::new();
    for (key, value) in [
        ("agent_id", text(id)),
        ("address", text(&format!("unix:{socket}"))),
        ("alive", Value::Bool(true)),
        ("name", text(name)),
        ("peers", Value::Array(peers)),
        ("pid", Value::from(std::process::id())),
        ("kind", text(kind)),
        ("cwd", text(cwd)),
        ("session", text("")),
        ("role", text("")),
        ("mission", text("")),
        ("parent", text("")),
        ("member", text("")),
        ("state", text("idle")),
        ("started", text(&started)),
    ] {
        put(&mut record, key, value);
    }
    Ok(record)
}

/// The `finally` of `run`: drop the socket if the record is still ours,
/// then let `registrations` mark it offline.
pub fn unregister(registry: &Path, registration: &Registration) -> Result<()> {
    let _guard = lock::locked(&registry.join(".lock"), true)?;
    let id = field(&registration.record, "agent_id");
    let live = reg::read_record(&registry.join(format!("{id}.json")))?;
    let ours = Value::from(std::process::id());
    if get(&live, "pid") == Some(&ours) {
        remove(&registration.socket)?;
    }
    reg::registrations(registry, &Records::new(), &Probe::system())?;
    Ok(())
}

/// `run(argv)`. `make` builds the socket half once the agent is registered;
/// `()` is plain passthrough. Panes are read only when `TMUX` is set.
pub fn run<H: Hooks>(
    argv: &[OsString],
    panes: Option<&mut dyn Panes>,
    make: impl FnOnce(&Path, &Registration) -> H,
) -> Result<i32> {
    let root = Paths::from_env().state_root();
    let registry = root.join("registry");
    let argv0 = argv
        .first()
        .and_then(|a| a.to_str())
        .ok_or_else(|| Error::Value("expected a UTF-8 path".into()))?;
    let env_name = env::var_os("TMUX_AGENTS_NAME");
    // A name Python could not match against its pattern.
    let env_name = env_name.as_ref().map(|n| n.to_str().unwrap_or(" "));
    let (kind, name) = agent_name(env_name, argv0)?;
    let peers = env::var("TMUX_AGENTS_MCP_PEERS").unwrap_or_default();
    let peers: Vec<&str> = peers.split_whitespace().collect();
    let tmux = env::var_os("TMUX").is_some_and(|v| !v.is_empty());
    let registration = register(&registry, panes.filter(|_| tmux), &name, &peers, &kind)?;
    let body = (|| {
        let child = match spawn(argv, &name, &registration.socket) {
            Ok(child) => child,
            Err(e) => return exec_failed(&e, argv0),
        };
        let mut hooks = make(&root, &registration);
        Ok(session(child, &mut hooks)?)
    })();
    unregister(&registry, &registration)?;
    body
}

/// The child's `print(error)` and `os._exit(127)` after a failed `execvp`,
/// as the pty would have relayed it to a raw stdin's tty.
fn exec_failed(error: &io::Error, argv0: &str) -> Result<i32> {
    let saved = if isatty(0) { Some(setraw(0)?) } else { None };
    let path = env::var("PATH").unwrap_or_else(|_| "/bin:/usr/bin".into());
    let file = match path.rsplit(':').next() {
        Some(dir) if !argv0.contains('/') && error.kind() == io::ErrorKind::NotFound => {
            format!("{dir}/{argv0}")
        }
        _ => argv0.to_owned(),
    };
    let mut out = io::stdout().lock();
    let written = write!(out, "{}: '{file}'\r\n", errno_text(error)).and_then(|()| out.flush());
    if let Some(saved) = &saved {
        restore_tty(saved)?;
    }
    match written {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e.into()),
        _ => Ok(127),
    }
}
