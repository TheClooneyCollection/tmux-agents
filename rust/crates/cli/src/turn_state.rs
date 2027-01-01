//! Shared per-pane turn state executor (M151 T97f2).
//!
//! `bin/turn-state.sh`: turn evidence from delivery and hooks. One event
//! runs under the pane's `.turn-PANE.lock`, separately from accounting.
//!
//! The shell body ran in `bash -c` without `set -e`: a failed step does not
//! stop the event, and its status is that of the last step that ran. Strict
//! mode is a direct call under tmux-ask's `set -e`: the first failed step
//! aborts with its status.
use crate::adapters::sessions_dir;
use std::{
    env,
    ffi::{CString, OsStr},
    fs,
    os::unix::ffi::OsStrExt,
    path::Path,
    process::Stdio,
    time::{SystemTime, UNIX_EPOCH},
};
use ta_core::turn::{self, BeginEnd, EndGuard};
use ta_store::{identity, lock};
use ta_tmux::options;

pub(crate) type Status = Result<(), u8>;

/// The `turn_event` events and their arguments.
pub(crate) enum Event<'a> {
    /// `turn_message_delivered PANE KIND TOKEN`.
    Delivered { kind: &'a str, token: &'a str },
    /// `turn_begin PANE KIND SOURCE`.
    Start { kind: &'a str, source: &'a str },
    /// `turn_progress PANE`.
    Progress,
    /// `turn_needs_you PANE TEXT`.
    Attention(&'a str),
    /// `turn_end PANE JSON REBOUND`.
    End { json: &'a str, rebound: &'a str },
}

/// `turn_event PANE EVENT ARGS...`.
pub(crate) fn event(pane: &str, event: &Event) -> Status {
    let dir = sessions_dir();
    if let Err(e) = fs::create_dir_all(&dir) {
        eprintln!("mkdir: {}: {}", dir.display(), strerror(&e));
        return Err(1);
    }
    let path = dir.join(format!(".turn-{pane}.lock"));
    let _held = lock::locked(&path, true).map_err(|e| {
        eprintln!("{}", strerror(&e));
        255u8
    })?;
    unlocked(pane, event)
}

/// `_turn_event PANE EVENT ARGS...` for a caller already holding the lock.
pub(crate) fn unlocked(pane: &str, event: &Event) -> Status {
    Turn(pane, false).event(event)
}

/// `_turn_event PANE EVENT ARGS...` called at the top level of a `set -e`
/// script, the caller holding the lock.
pub(crate) fn unlocked_strict(pane: &str, event: &Event) -> Status {
    Turn(pane, true).event(event)
}

impl<'a> Event<'a> {
    /// The shell form `EVENT ARGS...`, missing arguments empty as
    /// `${N:-}`; `None` for an unknown event, which bash ignored.
    pub(crate) fn parse(args: &[&'a str]) -> Option<Self> {
        let arg = |i: usize| args.get(i).copied().unwrap_or_default();
        Some(match arg(0) {
            "delivered" => Self::Delivered {
                kind: arg(1),
                token: arg(2),
            },
            "start" => Self::Start {
                kind: arg(1),
                source: arg(2),
            },
            "progress" => Self::Progress,
            "attention" => Self::Attention(arg(1)),
            "end" => Self::End {
                json: arg(1),
                rebound: arg(2),
            },
            _ => return None,
        })
    }
}

fn strerror(e: &std::io::Error) -> String {
    let text = e.to_string();
    text.split(" (os error")
        .next()
        .unwrap_or_default()
        .to_owned()
}

fn now() -> String {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs()).to_string()
}

fn status(ran: std::io::Result<std::process::ExitStatus>) -> Status {
    match ran {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(s.code().map_or(1, |c| c as u8)),
        Err(_) => Err(127),
    }
}

/// `_agent_work PANE OP VALUE EXTRA` through the shared work route.
pub(crate) fn work(pane: &str, op: &str, value: &str, extra: &str) -> Status {
    let action = crate::cmd::work::Action {
        op: op.as_bytes(),
        value: value.as_bytes(),
        now: extra.as_bytes(),
        ..Default::default()
    };
    crate::cmd::work::apply(pane.as_bytes(), &action)
}

/// `pane_name_kind PANE`: the record's naming kind, else the foreground
/// command.
pub(crate) fn name_kind(pane: &str) -> String {
    let id = display(pane, "#{@agent_id}");
    let homes = || options::codex_homes(None, &mut options::settings(None));
    let record = |id: &str| {
        let kind = identity::record_get(&sessions_dir(), id, b"kind").unwrap_or_default();
        String::from_utf8_lossy(&kind).into_owned()
    };
    let spawn_bin = env::var_os("TMUX_SPAWN_BIN");
    let path = env::var_os("PATH").unwrap_or_default();
    let executable = |name: &str| {
        let found = ta_core::launch::agent_executable(
            OsStr::new(name),
            spawn_bin.as_deref(),
            &path,
            executable_file,
        );
        found.is_some()
    };
    let command = || display(pane, "#{pane_current_command}");
    ta_core::launch::pane_name_kind(&id, record, homes, executable, command)
}

/// `[ -f "$x" ] && [ -x "$x" ]`.
fn executable_file(path: &Path) -> bool {
    let Ok(c) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: c is a valid NUL-terminated path for the duration of the call.
    path.is_file() && unsafe { libc::access(c.as_ptr(), libc::X_OK) } == 0
}

/// `tmux display-message -p -t PANE FORMAT 2>/dev/null`, trailing newlines off.
fn display(pane: &str, format: &str) -> String {
    let out = ta_tmux::cmd::command()
        .args(["display-message", "-p", "-t", pane, format])
        .stderr(Stdio::null())
        .output();
    let out = out.map(|o| o.stdout).unwrap_or_default();
    String::from_utf8_lossy(&out).trim_end_matches('\n').into()
}

/// The pane, and whether `set -e` applies (strict).
struct Turn<'a>(&'a str, bool);

impl Turn<'_> {
    /// A step's status as `set -e` sees it: strict keeps a failure.
    fn step(&self, s: Status) -> Status {
        if self.1 {
            s
        } else {
            Ok(())
        }
    }

    /// `_turn_get KEY` and its status.
    fn query(&self, key: &str) -> (Status, String) {
        let out = ta_tmux::cmd::command()
            .args(["show-options", "-pqv", "-t", self.0, &format!("@{key}")])
            .output();
        match out {
            Ok(o) => {
                let text = String::from_utf8_lossy(&o.stdout);
                (status(Ok(o.status)), text.trim_end_matches('\n').into())
            }
            Err(e) => (status(Err(e)), String::new()),
        }
    }

    /// `_turn_get KEY` in a test, where `set -e` does not apply.
    fn get(&self, key: &str) -> String {
        self.query(key).1
    }

    /// `VAR="$(_turn_get KEY)"`, which `set -e` checks.
    fn read(&self, key: &str) -> Result<String, u8> {
        let (ran, value) = self.query(key);
        self.step(ran).map(|()| value)
    }

    /// `_turn_unset KEY...`: one tmux call per key.
    fn unset(&self, keys: &[&str]) -> Status {
        let mut last = Ok(());
        for key in keys {
            let mut tmux = ta_tmux::cmd::command();
            tmux.args(["set-option", "-pu", "-t", self.0, &format!("@{key}")]);
            last = status(tmux.status());
            if last.is_ok() {
                crate::adapters::record_options(self.0, &[(&format!("@{key}"), "")]);
            }
            self.step(last)?;
        }
        last
    }

    fn set(&self, key: &str, value: &str) -> Status {
        let option = format!("@{key}");
        let mut tmux = ta_tmux::cmd::command();
        tmux.args(["set-option", "-p", "-t", self.0, &option, value]);
        let set = status(tmux.status());
        if set.is_ok() {
            crate::adapters::record_options(self.0, &[(&option, value)]);
        }
        set
    }

    /// `_turn_event`: shell panes take no turn evidence.
    fn event(&self, event: &Event) -> Status {
        if !turn::event_applies(&self.get("shell")) {
            return Ok(());
        }
        match *event {
            Event::Delivered { kind, token } => {
                if !(self.get("tracked") == "1" && name_kind(self.0) == "codex") {
                    return Ok(());
                }
                self.step(self.set("last_delivered", token))?;
                self.begin(kind, "delivery")
            }
            Event::Start { kind, source } => self.begin(kind, source),
            Event::Progress => self.begin("message", "progress"),
            Event::Attention(text) => {
                let mut tmux = ta_tmux::cmd::command();
                tmux.args(["set-option", "-p", "-t", self.0, "@explicit_needs_you", "1"])
                    .args([";", "set-option", "-p", "-t", self.0, "@activity", text]);
                let set = status(tmux.status());
                if set.is_ok() {
                    crate::adapters::record_options(self.0, &[("@activity", text)]);
                }
                self.step(set)?;
                work(self.0, "state", "needs_you", "")
            }
            Event::End { json, rebound } => self.end(json, rebound),
        }
    }

    /// `_turn_begin KIND SOURCE`.
    fn begin(&self, kind: &str, source: &str) -> Status {
        let (state, began) = (self.read("state")?, self.read("turn_began")?);
        // Only a notice reads the permission mark, as the shell does.
        let perm = if kind == "notice" {
            self.get("perm_since")
        } else {
            String::new()
        };
        let plan = turn::begin_plan(kind, source, &state, &began, &perm);
        if plan.unset_digest {
            self.step(self.unset(&["notes_digest_at"]))?;
        }
        if plan.unset_activity {
            self.step(self.unset(&["activity"]))?;
        }
        if plan.set_began {
            self.step(self.set("turn_began", &now()))?;
        }
        match plan.end {
            BeginEnd::NeedsYou => work(self.0, "state", "needs_you", ""),
            BeginEnd::Keep => Ok(()),
            BeginEnd::Working => {
                self.step(self.unset(&["explicit_needs_you", "asking"]))?;
                self.step(work(self.0, "perm", "", ""))?;
                work(self.0, "state", "working", "")
            }
        }
    }

    /// The `end` event: a stale notify leaves a newer delivery's turn open.
    fn end(&self, json: &str, rebound: &str) -> Status {
        if !json.is_empty() {
            let latest = self.read("last_delivered")?;
            match turn::end_guard(json.as_bytes(), latest.as_bytes(), rebound.as_bytes()) {
                EndGuard::Skip => return Ok(()),
                EndGuard::Proceed { forget_delivered } if forget_delivered => {
                    self.step(self.unset(&["last_delivered"]))?;
                }
                EndGuard::Proceed { .. } => (),
            }
        }
        self.step(self.unset(&["turn_began"]))?;
        let state = self.read("state")?;
        let (parent, perm) = if state == "needs_you" {
            (false, self.get("perm_since"))
        } else {
            (!self.get("parent").is_empty(), String::new())
        };
        let plan = turn::end_plan(&state, parent, &perm);
        if plan.clear_perm {
            self.step(work(self.0, "perm", "", ""))?;
        }
        self.step(work(self.0, plan.action, plan.state, ""))?;
        self.set("notes_idle_since", &now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_form_events_default_missing_arguments_to_empty() {
        let end = Event::parse(&["end"]);
        assert!(matches!(
            end,
            Some(Event::End {
                json: "",
                rebound: ""
            })
        ));
        let note = Event::parse(&["delivered", "notice", "m1"]);
        assert!(matches!(
            note,
            Some(Event::Delivered {
                kind: "notice",
                token: "m1"
            })
        ));
        assert!(matches!(
            Event::parse(&["attention", "x"]),
            Some(Event::Attention("x"))
        ));
        assert!(matches!(Event::parse(&["progress"]), Some(Event::Progress)));
        assert!(Event::parse(&["bogus"]).is_none());
    }

    // L2b: what the event writes reaches a MemStore record; turn keys that
    // are not registry fields leave it alone.
    #[test]
    fn turn_option_writes_reach_the_record() {
        use ta_store::{registry, store::MemStore, store::Store};
        let store = MemStore::new();
        let id = "a000000000001";
        let raw = format!(r#"{{"_mirror":{{}},"address":"tmux:%1","agent_id":"{id}"}}"#);
        store.put(&format!("{id}.json"), raw.as_bytes()).unwrap();
        let write = |pairs: &[(&str, &str)]| registry::record_options(&store, "%1", None, pairs);
        assert!(write(&[("@activity", "asks you")]).unwrap());
        assert!(!write(&[("@turn_began", "5")]).unwrap());
        assert!(write(&[("@activity", "")]).unwrap());
        let record = registry::agent::read(&store, id).unwrap();
        assert_eq!(record["activity"], "");
        assert_eq!(record["_mirror"]["activity"], "");
        assert!(record.get("turn_began").is_none());
    }

    #[test]
    fn strict_steps_keep_the_first_failure() {
        assert_eq!(Turn("%1", false).step(Err(3)), Ok(()));
        assert_eq!(Turn("%1", true).step(Err(3)), Err(3));
        assert_eq!(Turn("%1", true).step(Ok(())), Ok(()));
    }
}
