//! Command dependencies. The pane session owns the caller identity and socket.
use crate::panes::Result;
use std::collections::HashMap;
use std::sync::atomic::AtomicI32;
use std::{
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};
use ta_core::mission::cli::{Args as MissionArgs, Result as MissionResult};

pub struct Ports<'a> {
    pub tmux: &'a mut dyn Tmux,
    pub fs: &'a dyn Files,
    pub proc: &'a dyn Process,
    pub git: &'a dyn Git,
    pub clock: &'a dyn Clock,
    pub env: &'a dyn Environment,
}

#[derive(Debug, Default, PartialEq, Eq, Clone)]
pub struct Output {
    pub code: u8,
    pub stdout: Vec<u8>,
}

pub trait Tmux {
    fn require(&self) -> Result<()>;
    fn refresh(&mut self) -> Result<()>;
    fn identify(&mut self, mode: &str) -> Result<String>;
    fn trusted(&self) -> bool;
    fn require_trusted(&self) -> Result<()>;
    fn name(&self, pane: &str) -> String;
    fn auto_name(&mut self, pane: &str) -> Result<String>;
    fn id(&self, pane: &str) -> String;
    fn command(&self, pane: &str) -> String;
    fn location(&self, pane: &str) -> String;
    fn peers(&mut self, pane: &str) -> Vec<String>;
    fn closed(&self, pane: &str) -> String;
    fn name_by_id(&mut self, id: &str) -> String;
    /// `wrapper_peers`: the MCP wrapper's peer lines for PANE as SENDER.
    fn wrapper_peers(&self, pane: &str, sender: &str, ids: bool, only_me: bool) -> Result<String>;
    fn wrapped(&self, target: &str) -> bool;
    fn find(&self, target: &str) -> Result<String>;
    fn shell(&self, pane: &str) -> bool;
    fn require_agent(&self, pane: &str) -> Result<()>;
    fn descendant(&self, child: &str, parent: &str) -> bool;
    fn resolve_peer(&mut self, pane: &str, target: &str) -> Result<String>;
    fn capture(&self, args: &[&str]) -> Result<Output>;
}
/// The pane and identity questions commands share: the caller, names,
/// pane options, identity records and plain tmux commands. Command traits
/// build on it and keep only what is theirs.
pub trait Host {
    fn require(&self) -> Result<()>;
    fn trusted(&self) -> bool;
    /// `require_trusted_pane ""`.
    fn require_trusted(&self) -> Result<()>;
    /// `self_pane ""`.
    fn identify(&mut self) -> Result<String>;
    fn require_agent(&self, pane: &str) -> Result<()>;
    /// `find_pane NAME`; empty when nothing matches.
    fn find(&self, name: &str) -> String;
    /// `resolve_pane TARGET`.
    fn resolve(&self, target: &str) -> Result<String>;
    fn resolve_peer(&mut self, pane: &str, target: &str) -> Result<String>;
    fn name(&self, pane: &str) -> String;
    fn agent_id(&self, pane: &str) -> String;
    /// A pane option such as `@parent`; empty when unset.
    fn option(&self, pane: &str, key: &str) -> String;
    /// `record_get ID KEY`; `None` for an unreadable record.
    fn record(&self, id: &str, key: &str) -> Option<String>;
    /// The record file exists.
    fn has_record(&self, id: &str) -> bool;
    /// `ensure_agent_ids`; a failure is printed and returned as its status.
    fn ensure_ids(&mut self) -> Code<()>;
    /// `migrate_turn_state`, failing as [`Host::ensure_ids`] does.
    fn migrate(&mut self) -> Code<()>;
    /// `tmux ARGS`, stderr shared: stdout without trailing newlines.
    fn tmux(&mut self, args: &[&str]) -> Result<String>;
    /// `display-message -p -t PANE FORMAT`.
    fn display(&self, pane: &str, format: &str) -> Result<String>;
    /// The caller's `tmux-agents` command words.
    fn viewer(&self) -> Vec<String>;
    /// The hidden-session prefix setting.
    fn prefix(&self) -> String;
}
/// A command's two output streams. `out` ends the process on a closed
/// reader, as `SIGPIPE` would.
pub trait Console {
    fn out(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn err(&mut self, text: &str);
    /// `out`, other write errors dropped as `print!` did.
    fn print(&mut self, text: &str) {
        let _ = self.out(text.as_bytes());
    }
}
/// What `tmux-ask`'s routing reads and holds beyond [`Host`]: the ask
/// snapshot, identity records and the shared identity lock. One object,
/// because the snapshot changes what name lookups see.
pub trait Ask: Host {
    fn auto_name(&mut self, pane: &str) -> Result<String>;
    fn closed(&self, pane: &str) -> String;
    fn alive(&self, pane: &str) -> bool;
    /// The pane id tmux reports for a target; empty when it has none.
    fn target(&self, target: &str) -> String;
    /// `find_pane_by_id`: `None` for an invalid ID.
    fn by_id(&self, id: &str) -> Option<String>;
    /// `agent_get PANE KEY`: the ask snapshot first, then the registry.
    fn get(&self, pane: &str, key: &str) -> Result<String>;
    /// The sender's ID, legacy imports when `import`, then the identity
    /// lock, held until the object is dropped.
    fn lock(&mut self, pane: &str, import: bool) -> Result<()>;
    /// Load the ask snapshot under the lock.
    fn snapshot(&mut self) -> Result<()>;
    /// `tmux-agents mission show`; `None` when it cannot be read.
    fn mission(&self, from: &str, id: &str) -> Option<String>;
    /// A registered agent outside tmux.
    fn direct_target(&self, name: &str) -> bool;
    /// Identity record IDs carrying this name.
    fn record_ids(&self, name: &str) -> Vec<String>;
}
/// A failure as its exit status, after any message was printed.
pub type Code<T> = std::result::Result<T, u8>;

/// `tmux-agent-report`'s effects beyond [`Host`] and [`Console`]: pane
/// options, turn transitions and the mission log.
pub trait Report: Host + Console {
    /// Swallow stdin, as `--codex-hook`.
    fn drain(&mut self);
    /// A tmux server answers.
    fn live(&self) -> bool;
    /// `PANE` when alive (empty when not), else `self_pane` acting as `from`.
    fn target(&mut self, from: &str, pane: &str) -> Code<String>;
    /// `@KEY` of a pane.
    fn get(&self, pane: &str, key: &str) -> Code<String>;
    /// `require_agent_pane; pane_name`.
    fn agent_name(&mut self, pane: &str) -> Code<String>;
    /// `tmux-agents-mission log --kind report`; false when it fails.
    fn mission_log(&mut self, name: &str, id: &str, line: &str) -> bool;
    fn track(&mut self, pane: &str) -> Code<()>;
    fn save_work(&mut self, pane: &str) -> Code<()>;
    fn set_activity(&mut self, pane: &str, text: &str) -> Code<()>;
    fn set_perm(&mut self, pane: &str, on: bool) -> Code<()>;
    fn set_working(&mut self, pane: &str) -> Code<()>;
    fn progress(&mut self, pane: &str) -> Code<()>;
    fn needs_you(&mut self, pane: &str, text: &str) -> Code<()>;
    fn tool(&mut self, pane: &str, tool: ta_core::turn::Tool) -> Code<()>;
    /// The Codex notify target: pane, rebound marker and user input.
    fn notify(&mut self, json: &str, agent: &str) -> Code<Option<(String, String, bool)>>;
    fn turn_start(&mut self, pane: &str) -> Code<()>;
    fn turn_end(&mut self, pane: &str, json: &str, rebound: &str, user_input: bool) -> Code<()>;
}
/// `tmux-notes`' world: the caller's identity, the state root and output.
pub trait Notes {
    fn out(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn err(&mut self, text: &str);
    /// The trusted pane's `@agent_id` for the statusline count; `None`
    /// outside tmux.
    fn pane_id(&self) -> Option<Vec<u8>>;
    /// `require_tmux`, `ensure_agent_ids`, `self_pane`,
    /// `require_agent_pane` and `ensure_agent_id`, its errors printed.
    fn identity(&mut self, from: &str) -> Code<String>;
    fn paths(&self) -> ta_store::paths::Paths;
    /// Seconds since the epoch.
    fn now(&self) -> f64;
}
/// What `tmux-spawn` reads about its caller beyond [`Host`], and the one
/// name it may give the caller.
pub trait Spawner: Host {
    fn name_kind(&mut self, pane: &str) -> String;
    fn path(&self, pane: &str) -> Option<String>;
    /// Every pane's `@agent`, for numbering a new name.
    fn names(&self) -> Vec<String>;
    fn set_name(&mut self, pane: &str, name: &str) -> Result<()>;
    /// `tmux-agents mission show --from ME ID`: its exit status.
    fn mission(&self, me: &str, id: &OsStr) -> u8;
}
/// `tmux-agents open`'s world: the caller, the named pane, the clients and
/// the three ways it shows a pane.
pub trait Opener {
    /// `require_trusted_pane ""`, checked only without `--from`.
    fn require_trusted(&self) -> Result<()>;
    fn require(&self) -> Result<()>;
    fn ensure_ids(&mut self) -> Result<()>;
    fn identify(&mut self) -> Result<String>;
    fn find(&self, name: &str) -> String;
    fn require_agent(&self, pane: &str) -> Result<()>;
    /// `display-message -p -t PANE FORMAT`.
    fn display(&self, pane: &str, format: &str) -> Result<String>;
    /// `list-clients` rows: name, session id and activity, tab separated.
    fn clients(&self) -> Result<String>;
    /// The hidden-session prefix setting.
    fn prefix(&self) -> String;
    /// The caller's `tmux-agents` command words, for the popup viewer.
    fn viewer(&self) -> Vec<String>;
    /// One tmux command, such as `switch-client` or `run-shell`.
    fn tmux(&mut self, args: &[&str]) -> Result<()>;
    fn out(&mut self, text: &str);
}
/// What `tmux-agents-start` reads and changes to claim the current pane:
/// its name, tty and identity, and a Codex wrapper's pin.
pub trait Claimer {
    fn self_pane(&mut self) -> Code<String>;
    /// `display-message -p -t PANE FORMAT` under `set -e`: tmux's status
    /// on failure, stderr hidden when `quiet`.
    fn display(&self, pane: &str, format: &str, quiet: bool) -> Code<OsString>;
    /// `show -pqv -t PANE KEY`; empty on failure.
    fn option(&self, pane: &str, key: &str) -> OsString;
    /// `pane_agent_id`; empty on failure.
    fn agent_id(&self, pane: &str) -> OsString;
    /// stdin's terminal, `None` when stdin is not one.
    fn stdin_tty(&self) -> Option<OsString>;
    fn var(&self, key: &str) -> Option<OsString>;
    /// `pane_agent_command PANE --detect`: its exit status.
    fn detect(&self, pane: &str) -> i32;
    /// Every pane whose `@agent_id` is ID, one per line.
    fn owners(&self, id: &OsStr) -> Code<OsString>;
    fn has_record(&self, id: &OsStr) -> bool;
    /// `if-shell -F -t PANE GUARD ACTION`.
    fn if_shell(&mut self, pane: &str, guard: &str, action: &OsStr) -> Code<()>;
    /// `ensure_agent_ids; migrate_turn_state`.
    fn migrate(&mut self) -> Code<()>;
    /// `ensure_agent_id PANE ID` found the pane.
    fn claim_id(&mut self, pane: &str, id: &OsStr) -> bool;
}
/// What `tmux-agents chain` needs to open a project's chain window: the
/// project server and the `start chain` it hands over to.
pub trait Projects {
    /// `tmux [-L SOCKET] ARGS`, stdin and stderr shared: its stdout without
    /// trailing newlines, or its exit status.
    fn tmux(&mut self, args: &[&OsStr]) -> Code<Vec<u8>>;
    /// `tmux [-L SOCKET] has-session`.
    fn has_session(&mut self) -> bool;
    /// `tmux-agents start chain ARGS` with ENV, captured the same way.
    fn start(&mut self, args: &[OsString], env: &[(&str, Vec<u8>)]) -> Code<Vec<u8>>;
    fn warn(&mut self, text: &str);
}
/// The closed sub agent records `tmux-spawn --resume` chooses from.
pub trait Closed {
    /// `find_pane_by_id ID`: the live pane holding a valid ID, else empty.
    fn pane_by_id(&self, id: &str) -> String;
    /// A live pane's `@agent`.
    fn label(&self, pane: &str) -> String;
    /// `record_get ID KEY`; its status when unreadable.
    fn record(&self, id: &str, key: &str) -> Code<String>;
    /// The record file exists.
    fn has_record(&self, id: &str) -> bool;
    /// Records whose name is NAME, in glob order.
    fn ids_by_name(&self, name: &str) -> Vec<String>;
    /// Every record file name, sorted.
    fn ids(&self) -> Vec<String>;
    fn out(&mut self, text: &str);
    fn err(&mut self, text: &str);
}
/// `tmux-agents mission`'s world beyond its store: the caller, the clock,
/// the helper limit, live agents, notifications, `send` and output.
pub trait Mission {
    /// `require_trusted_pane; require_tmux; pane_name "$(self_pane)"`.
    fn caller(&mut self) -> Result<String>;
    /// The project's mission directory.
    fn directory(&self) -> io::Result<PathBuf>;
    /// Seconds since the epoch, as text.
    fn now(&self) -> String;
    /// `@tmux_agents_interface_limit`, else 5.
    fn limit(&self) -> String;
    /// Live agent names to their IDs.
    fn registration(&self) -> HashMap<String, String>;
    /// `TMUX_AGENTS_ID`.
    fn agent_id(&self) -> String;
    /// `tmux-ask --from AUTHOR MODE PEER TEXT` succeeded.
    fn notify(&mut self, author: &str, mode: &str, peer: &str, text: &str) -> io::Result<bool>;
    /// The `send` text from its argument or stdin.
    fn text(&mut self, a: &MissionArgs) -> MissionResult<String>;
    fn send(&mut self, dir: &Path, a: &MissionArgs, author: &str, body: &str) -> MissionResult<()>;
    fn out(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// The signal received while a lock or notification was in progress.
    fn pending(&self) -> &AtomicI32;
}
/// What the agent picker's actions do: tmux, closed records, the helper
/// commands it runs and the picker it reopens.
pub trait Picker {
    fn require(&self) -> Result<()>;
    /// `tmux ARGS`, stderr shared: stdout without trailing newlines.
    fn tmux(&mut self, args: &[&str]) -> Result<String>;
    /// The hidden-session prefix setting.
    fn prefix(&self) -> String;
    /// Remove a closed record and its lock.
    fn remove_record(&mut self, id: &str) -> Result<()>;
    /// `tmux-NAME ARGS` in the foreground, succeeding.
    fn run(&mut self, name: &str, args: &[&str]) -> Result<()>;
    /// `tmux-spawn --resume-id ID`: the reopened pane (empty when none
    /// holds the ID), or the command's output when it failed.
    fn resume(&mut self, id: &str) -> std::result::Result<String, String>;
    /// `tmux-agents` as a quoted shell line.
    fn viewer(&self) -> String;
    /// Show a shell command's output, then wait for Enter.
    fn show_command(&mut self, target: &str) -> Result<()>;
    /// Attach this terminal to SESSION and select WINDOW.
    fn attach(&mut self, session: &str, window: &str) -> Result<()>;
    /// Replace this process with the picker again.
    fn reopen(&mut self, args: &[&str]) -> Result<()>;
}
/// What one board snapshot reads beyond the mission and session files
/// under its state root.
pub trait Board {
    fn state_root(&self) -> PathBuf;
    /// The registry's pane rows for the board FORMAT, under STATE.
    fn pane_rows(
        &mut self,
        state: &Path,
        format: &str,
    ) -> std::result::Result<Vec<Vec<String>>, String>;
    /// `tmux ARGS` for the hidden-location probe: stdout, or None.
    fn probe(&self, args: &[String]) -> Option<Vec<u8>>;
    fn var(&self, key: &str) -> Option<String>;
    /// The mission project name for a pane path.
    fn project_name(&self, path: &Path) -> Option<String>;
    fn cwd(&self) -> io::Result<PathBuf>;
    fn now(&self) -> u64;
    fn git(&self) -> &dyn ta_core::board::model::Git;
}
/// The board watch's keyboard and its selection file.
pub trait WatchInput {
    /// Whether a byte arrives within TIMEOUT milliseconds; a pending quit
    /// signal is an error.
    fn ready(&mut self, timeout: i32) -> io::Result<bool>;
    fn byte(&mut self) -> io::Result<u8>;
    /// The last snapshot's `SELECTED-ID COUNT` line, empty when none.
    fn selection(&self) -> String;
}
/// What the picker's row listing reads and writes.
pub trait PickerList {
    /// An environment variable, empty when unset.
    fn var(&self, key: &str) -> String;
    fn require(&self) -> Result<()>;
    /// Give every agent pane and closed record an agent ID.
    fn ensure_ids(&mut self) -> Result<()>;
    /// The built rows for MODE and SCOPE, and the builder's exit code.
    fn rows(&mut self, mode: &str, scope: &str, client: &str) -> (Vec<u8>, std::process::ExitCode);
    fn write(&mut self, path: &str, text: &str) -> io::Result<()>;
    fn out(&mut self, bytes: &[u8]);
    /// `tmux ARGS`, stderr shared: stdout without trailing newlines.
    fn tmux(&mut self, args: &[&str]) -> Result<String>;
    /// `tmux-agents` as a quoted shell line.
    fn viewer(&self) -> String;
}
/// What the status chip reads and does.
pub trait Chip {
    /// A setting: env override, else the global tmux option, else DEFAULT.
    fn setting(&mut self, env: &str, option: &str, default: &str) -> String;
    fn now(&self) -> u64;
    /// `CHIP_SPIN`, a fixed spinner frame for tests (empty when unset).
    fn spin(&self) -> String;
    /// `tmux list-panes -a -F FORMAT`, raw.
    fn panes(&mut self, format: &str) -> Result<Vec<u8>>;
    /// `tmux ARGS`, stderr shared: stdout without trailing newlines.
    fn tmux(&mut self, args: &[&str]) -> Result<String>;
    /// `tmux-agents` as a quoted shell line.
    fn agents_line(&self) -> String;
}
pub trait Files {
    fn entries(&self, path: &Path) -> Vec<PathBuf>;
    fn is_file(&self, path: &Path) -> bool;
    fn is_link(&self, path: &Path) -> bool;
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
    fn prune_messages(&self, dir: &Path, now: SystemTime) -> io::Result<()>;
}
pub trait Process {
    fn screen(&self, args: &[&str], pane: Option<&str>) -> Result<Output>;
}
pub trait Git {
    fn git(&self, dir: &Path, args: &[&str]) -> io::Result<Output>;
}
pub trait Clock {
    fn now(&self) -> SystemTime;
}
pub trait Environment {
    fn var(&self, name: &str) -> Option<OsString>;
    /// `var`, lossy, empty when unset.
    fn text(&self, name: &str) -> String {
        let value = self.var(name).unwrap_or_default();
        value.to_string_lossy().into_owned()
    }
}
impl Ports<'_> {
    pub fn wrapper(&self) -> bool {
        self.env
            .var("TMUX_AGENTS_SOCK")
            .is_some_and(|s| !s.is_empty())
    }
    pub fn state_root(&self) -> PathBuf {
        ta_store::paths::Paths::new(
            self.env.var("HOME").unwrap_or_default().into(),
            self.env.var("XDG_STATE_HOME"),
            self.env.var("TMUX").unwrap_or_default(),
        )
        .state_root()
    }
}
