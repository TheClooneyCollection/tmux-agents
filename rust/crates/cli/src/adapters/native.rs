//! The lib.sh lookups behind the shared pane host, in Rust (M151 T97g3,
//! shared by every unit since T97m):
//! `registry get`, `ensure_agent_ids` and `ensure_agent_id`,
//! `pane_name_kind`, `agent_name_by_id`, `pane_agent_command` and
//! `agents_core wrapper-peers`. Without `TMUX`, or when the Rust core unit
//! declines, the caller keeps its lib.sh call: bash runs plain `tmux`, which
//! is the default server there.

use super::{sessions_dir, Real};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::FromRawFd;
use std::path::Path;
use std::process::ExitCode;
use ta_core::launch::{agent_executable, pane_name_kind};
use ta_store::identity;
use ta_tmux::cmd::Tmux;
use ta_tmux::{options, prompt};

/// The server bash would reach: `TMUX`'s, else the default one. Always
/// `Some`; the `None` arms keep the bash fallbacks until T97p.
pub(crate) fn tmux() -> Option<Tmux> {
    Some(Tmux::from_env_or_plain())
}

fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `$(source lib.sh; FUNCTION ...)` as the Rust core unit runs it: `None`
/// when it declines, else its stdout without trailing newlines, `Err` when
/// it failed. The unit sets the Python umask, so the caller's is restored.
pub(crate) fn core(args: &[&str]) -> Option<Result<String, ()>> {
    let argv: Vec<OsString> = args.iter().map(OsString::from).collect();
    // SAFETY: umask has no preconditions; the old mask is put back below.
    let mask = unsafe { libc::umask(0o077) };
    let (code, out) =
        capture(|| crate::trace::call("core", || crate::cmd::core::run(&argv))).ok()?;
    // SAFETY: as above.
    unsafe { libc::umask(mask) };
    let code = code?;
    let text = lossy(&out).trim_end_matches('\n').to_owned();
    Some(if code == ExitCode::SUCCESS {
        Ok(text)
    } else {
        Err(())
    })
}

/// `registry get PANE OPTION`, through the core unit.
pub(crate) fn registry_get(pane: &str, option: &str) -> Option<Result<String, ()>> {
    tmux()?;
    core(&[
        "get",
        &super::registry_root().to_string_lossy(),
        pane,
        option,
    ])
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
