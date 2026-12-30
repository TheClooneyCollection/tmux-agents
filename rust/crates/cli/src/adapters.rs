//! Shared production adapters for the T97 ports (M151 T97h): the
//! `bin/lib.sh` helpers `record_set`, `agent_set`, `agent_unset`,
//! `registry sync`, `agent_save_work`, `record_closed` and `note_closed`,
//! plus the real server behind `ta_store::identity`.
//!
//! The registry and work actions run their Rust unit in this process. When
//! the core unit declines (data it cannot read as UTF-8), the registry
//! helper runs the lib.sh function as bash would, so its fallback applies. [`work`] is the one `_agent_work`
//! route every caller shares (T97m). Each helper returns the exit status
//! the bash function would, with the same stderr.

mod host;
pub(crate) mod module;
pub(crate) mod native;
pub(crate) mod project;

pub use host::Native;

use crate::cmd;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::io::{AsRawFd, IntoRawFd};
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use ta_core::ids::valid_agent_id;
use ta_store::{identity, paths::Paths, sessions};
use ta_tmux::cmd::Tmux;
use ta_tmux::panes::{Env, Panes};

/// `Err` is the helper's non-zero exit status; its message is printed.
pub type Status = Result<(), u8>;

/// The real server behind the `ta_store::identity` helpers.
pub struct Real<'a>(pub &'a Tmux);

impl identity::Tmux for Real<'_> {
    fn run(&mut self, args: &[&[u8]], quiet: bool) -> io::Result<(bool, Vec<u8>)> {
        let err = match quiet {
            true => Stdio::null(),
            false => Stdio::inherit(),
        };
        let mut cmd = self.0.command();
        cmd.args(args.iter().map(|a| OsStr::from_bytes(a)));
        let out = cmd.stdin(Stdio::null()).stderr(err).output()?;
        Ok((out.status.success(), out.stdout))
    }
}

/// `sessions_dir`.
pub fn sessions_dir() -> PathBuf {
    Paths::from_env().sessions_dir()
}

/// `${sessions%/sessions}/registry`, the root `registry` passes on.
fn registry_root() -> PathBuf {
    let dir = sessions_dir();
    dir.parent()
        .map_or_else(|| dir.clone(), |p| p.join("registry"))
}

/// Perl's `$!` text, without Rust's `(os error N)` suffix.
fn strerror(e: &io::Error) -> String {
    let text = e.to_string();
    match text.rfind(" (os error ") {
        Some(i) => text[..i].to_owned(),
        None => text,
    }
}

/// Perl `die "$!"` on script line `line`: the message, then `$!` as the
/// exit status. The lock alarm's own message exits with `EINTR`.
fn perl_die(e: &io::Error, line: u32) -> u8 {
    if e.kind() == io::ErrorKind::TimedOut {
        eprintln!("{e}");
        return libc::EINTR as u8;
    }
    eprintln!("{} at -e line {line}.", strerror(e));
    e.raw_os_error().map_or(255, |c| c as u8)
}

/// `record_set AGENT_ID KEY VALUE`: set one key, an empty VALUE removes it.
/// Error lines are those of the Perl body in `bin/lib.sh`.
pub fn record_set(id: &str, key: &[u8], value: &[u8]) -> Status {
    if !valid_agent_id(id) {
        return Err(1);
    }
    let dir = sessions_dir();
    if let Err(e) = fs::create_dir_all(&dir) {
        eprintln!("mkdir: {}: {}", dir.display(), strerror(&e));
        return Err(1);
    }
    let _lock = sessions::record_lock(&dir, id.as_bytes()).map_err(|e| perl_die(&e, 3))?;
    let mut record = sessions::read(&dir, id.as_bytes()).unwrap_or_default();
    record.insert(b"agent_id".to_vec(), id.as_bytes().to_vec());
    match value.is_empty() {
        true => record.remove(key),
        false => record.insert(key.to_vec(), value.to_vec()),
    };
    let tmp = dir.join(format!(".rec-{}", std::process::id()));
    let mut out = File::create(&tmp).map_err(|e| perl_die(&e, 15))?;
    // Perl's buffered print reports its errors at close.
    let written = out.write_all(&sessions::render(&record));
    let fd = out.into_raw_fd();
    // SAFETY: ownership passed to us above, and close is called exactly once.
    let closed = match unsafe { libc::close(fd) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    };
    written.and(closed).map_err(|e| perl_die(&e, 17))?;
    fs::rename(&tmp, dir.join(id)).map_err(|e| perl_die(&e, 18))
}

fn status(code: ExitCode) -> Status {
    match code == ExitCode::SUCCESS {
        true => Ok(()),
        false => Err(1),
    }
}

/// `source lib.sh && FUNCTION ARGS...` with this process's stdio.
fn lib(function: &str, args: &[&OsStr]) -> Status {
    let mut bash = Command::new("/bin/bash");
    bash.arg("-c")
        .arg(format!(r#"source "$0/lib.sh" && {function} "$@""#));
    let ran = bash.arg(crate::fallback::bin_dir()).args(args).status();
    match ran {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(s.code().map_or(1, |c| c as u8)),
        Err(e) => {
            eprintln!("tmux-agents-rs: {e}");
            Err(1)
        }
    }
}

/// `registry ACTION ARGS...` for the actions that print nothing. The Rust
/// unit sets the Python umask, so the caller's mask is restored after it.
fn registry(action: &str, args: &[&OsStr]) -> Status {
    let mut argv: Vec<OsString> = vec![action.into(), registry_root().into_os_string()];
    argv.extend(args.iter().map(|a| a.to_os_string()));
    // SAFETY: umask has no preconditions; the old mask is put back below.
    let mask = unsafe { libc::umask(0o077) };
    let done = crate::trace::call("core", || cmd::core::run(&argv));
    // SAFETY: as above.
    unsafe { libc::umask(mask) };
    match done {
        Some(code) => status(code),
        None => {
            let mut all: Vec<&OsStr> = vec![action.as_ref()];
            all.extend_from_slice(args);
            lib("registry", &all)
        }
    }
}

/// `registry sync`.
pub fn registry_sync() -> Status {
    registry("sync", &[])
}

/// `agent_set PANE OPTION VALUE...`.
pub fn agent_set(pane: &str, changes: &[&str]) -> Status {
    let mut args: Vec<&OsStr> = vec![pane.as_ref()];
    args.extend(changes.iter().map(OsStr::new));
    registry("set", &args)
}

/// `agent_unset PANE OPTION... 2>/dev/null`.
pub fn agent_unset_quiet(pane: &str, options: &[&str]) -> Status {
    let mut args: Vec<&OsStr> = vec![pane.as_ref()];
    args.extend(options.iter().map(OsStr::new));
    quiet(|| registry("unset", &args))
}

/// Run `f` with fd 2 on `/dev/null`, as `2>/dev/null` does.
fn quiet<T>(f: impl FnOnce() -> T) -> T {
    let null = File::options().write(true).open("/dev/null");
    // SAFETY: dup has no preconditions; a failure leaves stderr as it is.
    let saved = unsafe { libc::dup(2) };
    let redirected = match (&null, saved >= 0) {
        // SAFETY: both descriptors stay open for the call.
        (Ok(file), true) => (unsafe { libc::dup2(file.as_raw_fd(), 2) }) >= 0,
        _ => false,
    };
    let out = f();
    if redirected {
        // SAFETY: saved is the original stderr, still open.
        unsafe { libc::dup2(saved, 2) };
    }
    if saved >= 0 {
        // SAFETY: saved is ours and closed exactly once.
        unsafe { libc::close(saved) };
    }
    out
}

/// `_agent_work ARGS...` through the work unit in this process, with its
/// exit status. The unit never declines; `None` counts as status 1.
pub fn work(args: &[&OsStr]) -> Status {
    let argv: Vec<OsString> = args.iter().map(|a| a.to_os_string()).collect();
    match crate::trace::call("work", || cmd::work::run(&argv)) {
        Some(code) if code == ExitCode::SUCCESS => Ok(()),
        Some(code) => Err(exit_code(code)),
        None => Err(1),
    }
}

/// `require_python3`: its die message when python3 is not on `PATH`.
pub fn require_python3() -> ta_tmux::panes::Result<()> {
    if python3_on_path() {
        return Ok(());
    }
    let msg = "Python 3.9+ is required (python3 not found on PATH)";
    Err(ta_tmux::panes::Error::Die(msg.into()))
}

/// `command -v python3`, as `require_python3` checks it.
fn python3_on_path() -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|dir| {
        let file = dir.join("python3").into_os_string().into_vec();
        let Ok(c) = std::ffi::CString::new(file) else {
            return false;
        };
        // SAFETY: c is a valid NUL-terminated path for the duration of the call.
        unsafe { libc::access(c.as_ptr(), libc::X_OK) == 0 }
    })
}

/// An `ExitCode`'s status, read through its `Debug` form.
fn exit_code(code: ExitCode) -> u8 {
    let text = format!("{code:?}");
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(1)
}

/// `agent_save_work PANE`; a failed unit is status 1.
pub fn save_work(pane: &str) -> Status {
    let args: [&OsStr; 4] = [pane.as_ref(), "save".as_ref(), "".as_ref(), "".as_ref()];
    work(&args).map_err(|_| 1)
}

/// `record_closed PANE`: save the work of a sub agent that has a record.
pub fn record_closed(tmux: &Tmux, pane: &str) -> Status {
    let (_, name) = identity::pane_agent_id(&mut Real(tmux), pane.as_bytes());
    if name.is_empty() || !sessions_dir().join(OsStr::from_bytes(&name)).is_file() {
        return Ok(());
    }
    save_work(pane)
}

/// `note_closed PANE [CLOSER]`: before killing `pane`, tell each peer but
/// `closer` that the user closed it. `program` is bash's `$0`.
pub fn note_closed(tmux: &Tmux, program: &'static str, pane: &str, closer: &str) {
    let mut panes = Panes::new(tmux, Native(program), Env::from_env(program, ""));
    panes.note_closed(pane, closer);
}

/// `ensure_agent_id PANE "" [wrapper]`: the pane's agent ID, `None`
/// where bash returns 1. A lock failure prints its error.
pub fn ensure_agent_id(tmux: &Tmux, pane: &str, wrapper: bool) -> Option<String> {
    let dir = sessions_dir();
    match identity::ensure_agent_id(&mut Real(tmux), &dir, pane.as_bytes(), "", wrapper) {
        Ok(id) => id,
        Err(e) => {
            eprintln!("{e}");
            None
        }
    }
}

/// Plain `tmux` for `ta_store::identity`, as bash runs it: `TMUX`, when
/// set, picks the server, else the default server.
pub struct Plain;

impl identity::Tmux for Plain {
    fn run(&mut self, args: &[&[u8]], quiet: bool) -> io::Result<(bool, Vec<u8>)> {
        let err = match quiet {
            true => Stdio::null(),
            false => Stdio::inherit(),
        };
        let mut cmd = Command::new("tmux");
        cmd.args(args.iter().map(|a| OsStr::from_bytes(a)));
        let out = cmd.stdin(Stdio::null()).stderr(err).output()?;
        Ok((out.status.success(), out.stdout))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perl_failures_exit_with_errno() {
        assert_eq!(perl_die(&io::Error::from_raw_os_error(2), 3), 2);
        assert_eq!(perl_die(&io::Error::other("x"), 3), 255);
        let timeout = io::Error::new(io::ErrorKind::TimedOut, "lock timeout after 5 seconds: x");
        assert_eq!(perl_die(&timeout, 3), libc::EINTR as u8);
    }

    #[test]
    fn exit_codes_keep_their_status() {
        assert_eq!(exit_code(std::process::ExitCode::from(75)), 75);
        assert_eq!(exit_code(std::process::ExitCode::FAILURE), 1);
    }

    #[test]
    fn strerror_drops_the_os_error_suffix() {
        let e = io::Error::from_raw_os_error(2);
        assert_eq!(strerror(&e), "No such file or directory");
    }

    #[test]
    fn invalid_ids_return_one_silently() {
        assert_eq!(record_set("../x", b"k", b"v"), Err(1));
    }

    #[test]
    fn registry_root_sits_beside_sessions() {
        assert!(registry_root().ends_with("registry"));
        assert_eq!(registry_root().parent(), sessions_dir().parent());
    }
}
