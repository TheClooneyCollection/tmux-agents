//! Shared production adapters for the T97 ports (M151 T97h): the
//! `bin/lib.sh` helpers `record_set`, `agent_set`, `agent_unset`,
//! `registry sync`, `agent_save_work`, `record_closed` and `note_closed`,
//! plus the real server behind `ta_store::identity`.
//!
//! The registry and work actions run in this process. Each helper returns
//! the exit status the bash function would.

mod host;
pub(crate) mod module;
pub(crate) mod native;
use native::Live;
pub(crate) mod ports;
pub(crate) mod project;

pub use host::Native;

use crate::cmd;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::Stdio;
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
pub(crate) fn registry_root() -> PathBuf {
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
    let failed = |e: &io::Error| {
        eprintln!("tmux-agents: record {id}: {}", strerror(e));
        1
    };
    let _lock = sessions::record_lock(&dir, id.as_bytes()).map_err(|e| failed(&e))?;
    let mut record = sessions::read(&dir, id.as_bytes()).unwrap_or_default();
    record.insert(b"agent_id".to_vec(), id.as_bytes().to_vec());
    match value.is_empty() {
        true => record.remove(key),
        false => record.insert(key.to_vec(), value.to_vec()),
    };
    sessions::write(&dir, id.as_bytes(), &record).map_err(|e| match e {
        sessions::WriteError::Open(e) | sessions::WriteError::Close(e) => failed(&e),
    })
}

/// Record pane option writes tmux has taken in the pane's registry record
/// and its `_mirror`, in process and without tmux. Best effort: on a miss
/// or an error the next snapshot copies the live options, as it always did.
pub fn record_options(pane: &str, pairs: &[(&str, &str)]) {
    let _ = ta_store::registry::record_options_at(&registry_root(), pane, None, pairs);
}

/// `registry sync`.
pub fn registry_sync() -> Status {
    let sync = ta_store::registry::sync(&registry_root(), &mut Live::server());
    sync.map_err(|e| {
        native::registry_error(e);
        1
    })
}

fn owned(values: &[&str]) -> Vec<String> {
    values.iter().map(|&v| v.to_owned()).collect()
}

/// `agent_set PANE OPTION VALUE...`.
pub fn agent_set(pane: &str, changes: &[&str]) -> Status {
    let set = ta_store::registry::set(
        &registry_root(),
        &mut Live::server(),
        pane,
        &owned(changes),
        false,
    );
    set.map_err(|e| {
        native::registry_error(e);
        1
    })
}

/// `agent_unset PANE OPTION... 2>/dev/null`.
pub fn agent_unset_quiet(pane: &str, options: &[&str]) -> Status {
    let unset = ta_store::registry::set(
        &registry_root(),
        &mut Live::server(),
        pane,
        &owned(options),
        true,
    );
    unset.map_err(|_| 1)
}

/// `agent_save_work PANE`; a failed unit is status 1.
pub fn save_work(pane: &str) -> Status {
    let save = cmd::work::Action {
        op: b"save",
        ..Default::default()
    };
    cmd::work::apply(pane.as_bytes(), &save).map_err(|_| 1)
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
        let mut cmd = ta_tmux::cmd::command();
        cmd.args(args.iter().map(|a| OsStr::from_bytes(a)));
        let out = cmd.stdin(Stdio::null()).stderr(err).output()?;
        Ok((out.status.success(), out.stdout))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn invalid_registry_write_fails() {
        assert_eq!(super::agent_set("%1", &[]), Err(1));
    }
    use super::*;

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
