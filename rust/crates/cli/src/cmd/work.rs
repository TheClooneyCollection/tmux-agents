//! `_agent_work PANE OP [VALUE] [NOW] [IDENTITY] [KIND]`: the accounting
//! transaction from `bin/lib.sh`, then `registry sync` when options changed.
//!
//! The pane's work lock is held across the option read, the option update
//! and the record checkpoint; the record lock is taken inside it.
use crate::units::Outcome;
use std::{
    ffi::{OsStr, OsString},
    fs, io,
    os::unix::ffi::OsStrExt,
    path::Path,
    process::{Command, ExitCode, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
use ta_core::state::{self, Step};
use ta_store::{paths::Paths, sessions};
use ta_tmux::cmd::Tmux;

pub fn run(args: &[OsString]) -> Outcome {
    // Without TMUX, bash's tmux uses the default server; leave that to bash.
    let tmux = Tmux::from_env().ok()?;
    let arg = |i: usize| args.get(i).map_or(&b""[..], |a| a.as_bytes());
    let (pane, op) = (arg(0), arg(1));
    if is_shell(&tmux, pane) {
        return Some(ExitCode::SUCCESS);
    }
    let dir = Paths::from_env().sessions_dir();
    if let Err(e) = fs::create_dir_all(&dir) {
        eprintln!("mkdir: {}: {}", dir.display(), strerror(&e));
    }
    let now = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    };
    let job = Job {
        tmux: &tmux,
        dir: &dir,
        pane,
        op,
        value: arg(2),
        now: arg(3),
        identity: arg(4),
        kind: arg(5),
    };
    let mut changed = match job.transaction(now) {
        Ok(changed) => changed,
        Err(message) => {
            eprintln!("{message}");
            return Some(ExitCode::FAILURE);
        }
    };
    // Spawn/restore owners publish once after all launch options are ready.
    match op {
        b"spawn" | b"restore" => return Some(ExitCode::SUCCESS),
        b"save" => changed = true,
        _ => {}
    }
    if !changed {
        return Some(ExitCode::SUCCESS);
    }
    Some(registry_sync())
}

fn is_shell(tmux: &Tmux, pane: &[u8]) -> bool {
    let out = tmux
        .command()
        .args(["show-option", "-pqv", "-t"])
        .arg(OsStr::from_bytes(pane))
        .arg("@shell")
        .stderr(Stdio::inherit())
        .output();
    out.is_ok_and(|o| {
        let mut v = o.stdout.as_slice();
        while let Some(rest) = v.strip_suffix(b"\n") {
            v = rest;
        }
        v == b"1"
    })
}

/// The registry sync goes through lib.sh so the `core` unit switch applies.
fn registry_sync() -> ExitCode {
    let status = Command::new("/bin/bash")
        .arg("-c")
        .arg(r#"source "$0/lib.sh" && registry sync"#)
        .arg(crate::fallback::bin_dir())
        .status();
    match status {
        Ok(s) => ExitCode::from(s.code().map_or(1, |c| c as u8)),
        Err(e) => {
            eprintln!("tmux-agents-rs: work: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Perl's `$!` text, without Rust's `(os error N)` suffix.
fn strerror(e: &io::Error) -> String {
    let text = e.to_string();
    match text.rfind(" (os error ") {
        Some(i) => text[..i].to_owned(),
        None => text,
    }
}

fn perl_error(e: &io::Error, line: u32) -> String {
    if e.kind() == io::ErrorKind::TimedOut {
        e.to_string()
    } else {
        format!("{} at -e line {line}.", strerror(e))
    }
}

struct Job<'a> {
    tmux: &'a Tmux,
    dir: &'a Path,
    pane: &'a [u8],
    op: &'a [u8],
    value: &'a [u8],
    now: &'a [u8],
    identity: &'a [u8],
    kind: &'a [u8],
}

impl Job<'_> {
    /// `Ok(true)` when tmux options changed; `Err` is the Perl `die` text.
    fn transaction(&self, time: impl FnOnce() -> u64) -> Result<bool, String> {
        let pane = self.pane;
        if !state::valid_pane(pane) {
            return Err(state::INVALID_PANE.to_string());
        }
        if !self.now.is_empty() && !state::number(self.now) {
            return Err(state::INVALID_CLOCK.to_string());
        }
        let _work = sessions::work_lock(self.dir, pane)
            .map_err(|e| perl_error(&e, state::LINE_WORK_LOCK))?;
        let now = state::clock(self.now, time).map_err(|d| d.to_string())?;
        let row = self.read_row()?;
        let Some((found, mut v)) = state::parse_row(&row) else {
            eprintln!("{}", state::NO_ROW_WARNING);
            return Ok(false);
        };
        if found != pane {
            return Ok(false);
        }
        if !self.identity.is_empty() && v.get("agent_id") != self.identity {
            return Ok(false);
        }
        let before = v.clone();
        let step = state::apply(&mut v, self.op, self.value, now, self.kind, |id| {
            sessions::read(self.dir, id)
        })
        .map_err(|d| d.to_string())?;
        let Step::Applied { op } = step else {
            return Ok(false);
        };
        let cmd = state::updates(pane, &before, &v);
        let changed = !cmd.is_empty();
        if changed {
            self.set_options(&cmd)?;
        }
        if !state::persists(&op, &before, &v) {
            return Ok(changed);
        }
        let Some(id) = state::record_id(&op, self.value, &v) else {
            return Ok(changed);
        };
        self.save_record(&id, &op, now, &v)?;
        Ok(changed)
    }

    /// The pane's state row from tmux.
    fn read_row(&self) -> Result<Vec<u8>, String> {
        let row = self
            .tmux
            .command()
            .args(["display-message", "-p", "-t"])
            .arg(OsStr::from_bytes(self.pane))
            .arg(state::format())
            .stderr(Stdio::inherit())
            .output()
            .map_err(|e| perl_error(&e, state::LINE_TMUX_READ))?;
        Ok(row.stdout)
    }

    /// Runs the tmux option updates.
    fn set_options(&self, cmd: &[Vec<u8>]) -> Result<(), String> {
        let ok = self
            .tmux
            .command()
            .args(cmd.iter().map(|a| OsStr::from_bytes(a)))
            .stdout(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return Err(state::UPDATE_FAILED.to_string());
        }
        Ok(())
    }

    /// Updates the session record under its lock.
    fn save_record(&self, id: &[u8], op: &[u8], now: u64, v: &state::Values) -> Result<(), String> {
        let _record = sessions::record_lock(self.dir, id)
            .map_err(|e| perl_error(&e, state::LINE_RECORD_LOCK))?;
        let mut record = sessions::read(self.dir, id).unwrap_or_default();
        state::update_record(&mut record, id, self.pane, op, now, v);
        sessions::write(self.dir, id, &record).map_err(|e| match e {
            sessions::WriteError::Open(e) => perl_error(&e, state::LINE_RECORD_OPEN),
            sessions::WriteError::Close(e) => perl_error(&e, state::LINE_RECORD_CLOSE),
        })
    }
}
