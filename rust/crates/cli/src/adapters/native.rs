//! The lib.sh lookups behind the shared pane host, in Rust (M151 T97g3,
//! shared by every unit since T97m):
//! `registry get`, `ensure_agent_ids` and `ensure_agent_id`,
//! `pane_name_kind`, `agent_name_by_id` and `pane_agent_command`, plus the
//! tmux side of the registry. Without `TMUX` they run on the default
//! server, as bash's plain `tmux` does. Unsupported inputs return no value.

use super::{sessions_dir, Real};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::FromRawFd;
use std::path::Path;
use ta_core::json::Value;
use ta_core::launch::{agent_executable, pane_name_kind};
use ta_store::{identity, registry as reg};
use ta_tmux::cmd::Tmux;
use ta_tmux::{options, prompt, snapshot};

/// The server bash would reach: `TMUX`'s, else the default one.
pub(crate) fn tmux() -> Tmux {
    Tmux::from_env_or_plain()
}

fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The pane side of the registry through `ta-tmux`; no server declines.
pub(crate) struct Live {
    tmux: Option<Tmux>,
    text: fn(Vec<u8>) -> reg::Result<String>,
}

impl Live {
    /// The server bash would reach.
    pub(crate) fn server() -> Self {
        Self::on(Some(tmux()))
    }

    /// `server`, or a host that declines every read.
    pub(crate) fn on(tmux: Option<Tmux>) -> Self {
        Self { tmux, text: utf8 }
    }

    /// The board's reads: text that is not UTF-8 is escaped as mission
    /// text, never declined.
    pub(crate) fn escaped() -> Self {
        let text = |raw: Vec<u8>| Ok(ta_core::mission::record::decode(&raw));
        Self {
            tmux: Some(tmux()),
            text,
        }
    }

    fn tmux(&self) -> reg::Result<&Tmux> {
        self.tmux.as_ref().ok_or(reg::Error::Decline)
    }
}

fn tmux_error(error: io::Error) -> reg::Error {
    reg::Error::Tmux(error.to_string())
}

fn utf8(bytes: Vec<u8>) -> reg::Result<String> {
    String::from_utf8(bytes).map_err(|_| reg::Error::Decline)
}

impl reg::Panes for Live {
    fn rows(&mut self, projection: &str, pane: &str) -> reg::Result<Vec<reg::Row>> {
        let rows = snapshot::pane_rows(self.tmux()?, projection, pane).map_err(tmux_error)?;
        let row = |row: snapshot::PaneRow| {
            let mut live = reg::Map::new();
            for (key, _) in reg::fields() {
                let raw = row.live.get(key).cloned().unwrap_or_default();
                live.insert(key.to_owned(), Value::String((self.text)(raw)?));
            }
            let view = (self.text)(row.view)?;
            Ok(reg::Row {
                pane: row.id,
                live,
                view,
            })
        };
        rows.into_iter().map(row).collect()
    }

    fn set(
        &mut self,
        target: &str,
        changes: &[String],
        unset: bool,
    ) -> reg::Result<Vec<(String, String)>> {
        let changes: Vec<&str> = changes.iter().map(String::as_str).collect();
        let updated =
            snapshot::set_options(self.tmux()?, target, &changes, unset).map_err(tmux_error)?;
        Ok(updated
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect())
    }
}

/// A failed registry action's message on stderr, as the core actions
/// printed it. A declined value prints nothing.
pub(crate) fn registry_error(error: reg::Error) {
    match error {
        reg::Error::Decline => {}
        reg::Error::Tmux(message) => eprintln!("{}", message.trim_end_matches('\n')),
        reg::Error::Io(error) => eprintln!("tmux-agents: {error}"),
    }
}

/// `registry get PANE OPTION`: empty when unset or on failure.
pub(crate) fn registry_get(pane: &str, option: &str) -> String {
    let root = super::registry_root();
    match reg::values(&root, &mut Live::server(), pane, &[option]) {
        Ok(values) => values.unwrap_or_default().concat(),
        Err(error) => {
            registry_error(error);
            String::new()
        }
    }
}

/// The registry commands use outside the sessions tree.
pub(crate) fn state_registry() -> std::path::PathBuf {
    ta_store::paths::Paths::from_env()
        .state_root()
        .join("registry")
}

/// A direct wrapper on a socket is registered as `name`.
pub(crate) fn wrapped(name: &str) -> bool {
    reg::peers::wrapped(&state_registry(), name).unwrap_or_else(|e| {
        registry_error(e);
        false
    })
}

/// `wrapper_peers PANE SENDER IDS ONLY_ME`: the asker's `you:` line (a
/// direct wrapper's) and its peers, `None` after a failure.
pub(crate) fn wrapper_peers(pane: &str, sender: &str, ids: bool, only_me: bool) -> Option<String> {
    let (sock, name) = (
        std::env::var("TMUX_AGENTS_SOCK"),
        std::env::var("TMUX_AGENTS_NAME"),
    );
    let asker = match pane.is_empty() {
        false => reg::peers::Asker::Pane(pane),
        true => reg::peers::Asker::Direct {
            sock: sock.as_deref().ok()?,
            name: match &name {
                Err(std::env::VarError::NotUnicode(_)) => return None,
                name => name.as_deref().ok(),
            },
            sender,
        },
    };
    let lines = peer_lines(&asker, ids, only_me)
        .map_err(registry_error)
        .ok()?;
    if lines.is_none() {
        eprintln!("invalid wrapper identity");
    }
    Some(lines?.join("\n"))
}

fn peer_lines(
    asker: &reg::peers::Asker,
    ids: bool,
    only_me: bool,
) -> reg::Result<Option<Vec<String>>> {
    use reg::peers::{peer_line, Peers};
    let (me, peers) =
        match reg::peers::wrapper_peers(&state_registry(), &mut Live::server(), asker)? {
            Peers::Unknown => return Ok(Some(Vec::new())),
            Peers::Invalid => return Ok(None),
            Peers::Found(me, peers) => (me, peers),
        };
    let mut lines = Vec::new();
    if matches!(asker, reg::peers::Asker::Direct { .. }) {
        let name = reg::scalar(reg::get(&me, "name").ok_or(reg::Error::Decline)?)?;
        if only_me {
            return Ok(Some(vec![name]));
        }
        let mut you = format!("you: {name} (direct)");
        if ids {
            you.push_str(" ID ");
            you.push_str(&reg::scalar(
                reg::get(&me, "agent_id").ok_or(reg::Error::Decline)?,
            )?);
        }
        lines.push(you);
    }
    for peer in &peers {
        lines.push(peer_line(peer, ids)?);
    }
    Ok(Some(lines))
}

/// Run `f` with fd 1 on a pipe, as `$(...)` does, and return what it wrote.
pub(crate) fn capture<T>(f: impl FnOnce() -> T) -> io::Result<(T, Vec<u8>)> {
    io::stdout().flush()?;
    let mut fds = [0; 2];
    // SAFETY: fds has room for the two descriptors pipe writes.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: pipe returned both descriptors, owned here from now on.
    let (mut reader, writer) = unsafe { (File::from_raw_fd(fds[0]), File::from_raw_fd(fds[1])) };
    let drain = std::thread::spawn(move || {
        let mut out = Vec::new();
        reader.read_to_end(&mut out).map(|_| out)
    });
    // SAFETY: dup has no preconditions.
    let saved = unsafe { libc::dup(1) };
    // SAFETY: the pipe's write end stays open for the call.
    if saved < 0 || unsafe { libc::dup2(fds[1], 1) } < 0 {
        return Err(io::Error::last_os_error());
    }
    drop(writer);
    let value = f();
    let _ = io::stdout().flush();
    // SAFETY: saved is the original stdout, still open; closed exactly once.
    unsafe {
        libc::dup2(saved, 1);
        libc::close(saved);
    }
    let out = drain.join().map_err(|_| io::Error::other("capture"))??;
    Ok((value, out))
}

/// A failed identity step: its message, as bash's stderr shows it.
fn failed(e: &io::Error) {
    eprintln!("{e}");
}

/// `ensure_agent_ids`.
pub(crate) fn ensure_ids(tmux: &Tmux) -> Result<(), ()> {
    identity::ensure_agent_ids(&mut Real(tmux), &sessions_dir(), None).map_err(|e| failed(&e))
}

/// `ensure_agent_ids; ensure_agent_id PANE`.
pub(crate) fn ensure_id(tmux: &Tmux, pane: &str) -> Result<(), ()> {
    ensure_ids(tmux)?;
    crate::adapters::ensure_agent_id(tmux, pane, false)
        .map(drop)
        .ok_or(())
}

/// `$(agent_name_by_id ID)`, empty on failure.
pub(crate) fn name_by_id(tmux: &Tmux, aid: &str) -> String {
    let name = identity::agent_name_by_id(&mut Real(tmux), &sessions_dir(), aid);
    name.map(|n| lossy(&n)).unwrap_or_default()
}

fn executable_file(path: &Path) -> bool {
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `c` is a valid NUL-terminated path.
    path.is_file() && unsafe { libc::access(c.as_ptr(), libc::X_OK) } == 0
}

fn record_kind(id: &str) -> String {
    let kind = identity::record_get(&sessions_dir(), id, b"kind");
    kind.map(|k| lossy(&k)).unwrap_or_default()
}

fn codex_homes(tmux: &Tmux) -> OsString {
    options::codex_homes(Some(tmux), &mut options::settings(Some(tmux)))
}

/// `$(tmux display-message -p -t PANE FORMAT 2>/dev/null)`.
fn display(tmux: &Tmux, pane: &str, format: &str) -> Option<String> {
    let mut cmd = tmux.command();
    cmd.args(["display-message", "-p", "-t", pane, format]);
    let out = cmd
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let out = out.output().ok().filter(|o| o.status.success())?;
    Some(lossy(&out.stdout).trim_end_matches('\n').to_owned())
}

/// `$(pane_name_kind PANE)` under `set -e`: empty when the pane is gone.
pub(crate) fn name_kind(tmux: &Tmux, pane: &str) -> String {
    let Some(aid) = display(tmux, pane, "#{@agent_id}") else {
        return String::new();
    };
    let mut command = Some(String::new());
    let bin = std::env::var_os("TMUX_SPAWN_BIN");
    let path = std::env::var_os("PATH").unwrap_or_default();
    let exe =
        |k: &str| agent_executable(OsStr::new(k), bin.as_deref(), &path, executable_file).is_some();
    let kind = pane_name_kind(
        &aid,
        record_kind,
        || codex_homes(tmux),
        exe,
        || {
            command = display(tmux, pane, "#{pane_current_command}");
            command.clone().unwrap_or_default()
        },
    );
    command.map(|_| kind).unwrap_or_default()
}

/// `$(pane_agent_command PANE)`, empty on failure.
pub(crate) fn agent_command(tmux: &Tmux, pane: &str) -> String {
    let mut host = prompt::LiveProcesses {
        record_kind,
        codex_homes: || codex_homes(tmux),
    };
    prompt::pane_agent_command(tmux, OsStr::new(pane), false, &mut host).unwrap_or_default()
}

/// The 0 to 0.49 s back-off, in 10 ms steps like `0.$((RANDOM % 5))$((RANDOM % 10))`.
pub(crate) fn pause() {
    let mut seed = [0u8; 2];
    let random = File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut seed));
    let steps = match random {
        Ok(()) => u64::from(seed[0] % 5) * 10 + u64::from(seed[1] % 10),
        Err(_) => u64::from(std::process::id() % 50),
    };
    std::thread::sleep(std::time::Duration::from_millis(steps * 10));
}
