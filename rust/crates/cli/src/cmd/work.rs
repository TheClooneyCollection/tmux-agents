//! `_agent_work PANE OP [VALUE] [NOW] [IDENTITY] [KIND]`: the accounting
//! transaction from `bin/lib.sh`, then `registry sync` when options changed.
//!
//! The pane's work lock is held across the option read, the option update
//! and the record checkpoint; the record lock is taken inside it.
use std::{
    ffi::OsStr,
    fs, io,
    os::unix::ffi::OsStrExt,
    path::Path,
    process::Stdio,
    time::{SystemTime, UNIX_EPOCH},
};
use ta_core::state::{self, Step};
use ta_store::{paths::Paths, sessions};
use ta_tmux::cmd::Tmux;

/// One accounting step: `op` and its `value`, an optional clock `now`,
/// the `identity` the pane must still have and the agent `kind`. `quiet`
/// keeps stderr silent, as `2>/dev/null` did.
#[derive(Default)]
pub struct Action<'a> {
    pub op: &'a [u8],
    pub value: &'a [u8],
    pub now: &'a [u8],
    pub identity: &'a [u8],
    pub kind: &'a [u8],
    pub quiet: bool,
}

impl Action<'_> {
    fn stderr(&self) -> Stdio {
        match self.quiet {
            true => Stdio::null(),
            false => Stdio::inherit(),
        }
    }

    fn say(&self, message: &str) {
        if !self.quiet {
            eprintln!("{message}");
        }
    }
}

/// Run `action` on `pane`; `Err` is the exit status after its message.
pub fn apply(pane: &[u8], action: &Action) -> Result<(), u8> {
    // Without TMUX, bash's tmux uses the default server, as plain does.
    let tmux = Tmux::from_env_or_plain();
    if is_shell(&tmux, pane, action) {
        return Ok(());
    }
    let dir = Paths::from_env().sessions_dir();
    if let Err(e) = fs::create_dir_all(&dir) {
        action.say(&format!("mkdir: {}: {}", dir.display(), strerror(&e)));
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
        action,
    };
    let mut changed = job.transaction(now).map_err(|message| {
        action.say(&message);
        1
    })?;
    // Spawn/restore owners publish once after all launch options are ready.
    match action.op {
        b"spawn" | b"restore" => return Ok(()),
        b"save" => changed = true,
        _ => {}
    }
    if !changed {
        return Ok(());
    }
    registry_sync(action.quiet)
}

fn is_shell(tmux: &Tmux, pane: &[u8], action: &Action) -> bool {
    let out = tmux
        .command()
        .args(["show-option", "-pqv", "-t"])
        .arg(OsStr::from_bytes(pane))
        .arg("@shell")
        .stderr(action.stderr())
        .output();
    out.is_ok_and(|o| {
        let mut v = o.stdout.as_slice();
        while let Some(rest) = v.strip_suffix(b"\n") {
            v = rest;
        }
        v == b"1"
    })
}

/// `registry sync`, its message left out when `quiet`.
fn registry_sync(quiet: bool) -> Result<(), u8> {
    let root = crate::adapters::registry_root();
    let mut live = crate::adapters::native::Live::server();
    ta_store::registry::sync(&root, &mut live).map_err(|e| {
        if !quiet {
            crate::adapters::native::registry_error(e);
        }
        1
    })
}

/// An I/O error's text, without Rust's `(os error N)` suffix.
fn strerror(e: &io::Error) -> String {
    let text = e.to_string();
    match text.rfind(" (os error ") {
        Some(i) => text[..i].to_owned(),
        None => text,
    }
}

/// A failed I/O step: what it was doing, then the error.
fn io_error(e: &io::Error, step: &str) -> String {
    format!("tmux-agents work: {step}: {}", strerror(e))
}

struct Job<'a> {
    tmux: &'a Tmux,
    dir: &'a Path,
    pane: &'a [u8],
    action: &'a Action<'a>,
}

impl Job<'_> {
    /// `Ok(true)` when tmux options changed; `Err` is the message to print.
    fn transaction(&self, time: impl FnOnce() -> u64) -> Result<bool, String> {
        let (pane, a) = (self.pane, self.action);
        if !state::valid_pane(pane) {
            return Err(state::INVALID_PANE.to_string());
        }
        if !a.now.is_empty() && !state::number(a.now) {
            return Err(state::INVALID_CLOCK.to_string());
        }
        let _work = sessions::work_lock(self.dir, pane).map_err(|e| io_error(&e, "work lock"))?;
        let now = state::clock(a.now, time).map_err(|d| d.to_string())?;
        let row = self.read_row()?;
        let Some((found, mut v)) = state::parse_row(&row) else {
            return Ok(false);
        };
        if found != pane {
            return Ok(false);
        }
        if !a.identity.is_empty() && v.get("agent_id") != a.identity {
            return Ok(false);
        }
        let before = v.clone();
        let step = state::apply(&mut v, a.op, a.value, now, a.kind, |id| {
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
        let Some(id) = state::record_id(&op, a.value, &v) else {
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
            .stderr(self.action.stderr())
            .output()
            .map_err(|e| io_error(&e, "tmux read"))?;
        Ok(row.stdout)
    }

    /// Runs the tmux option updates.
    fn set_options(&self, cmd: &[Vec<u8>]) -> Result<(), String> {
        let ok = self
            .tmux
            .command()
            .args(cmd.iter().map(|a| OsStr::from_bytes(a)))
            .stdout(Stdio::null())
            .stderr(self.action.stderr())
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return Err(state::UPDATE_FAILED.to_string());
        }
        Ok(())
    }

    /// Updates the session record under its lock.
    fn save_record(&self, id: &[u8], op: &[u8], now: u64, v: &state::Values) -> Result<(), String> {
        let _record =
            sessions::record_lock(self.dir, id).map_err(|e| io_error(&e, "record lock"))?;
        let mut record = sessions::read(self.dir, id).unwrap_or_default();
        state::update_record(&mut record, id, self.pane, op, now, v);
        sessions::write(self.dir, id, &record).map_err(|e| match e {
            sessions::WriteError::Open(e) => io_error(&e, "record write"),
            sessions::WriteError::Close(e) => io_error(&e, "record write"),
        })
    }
}
