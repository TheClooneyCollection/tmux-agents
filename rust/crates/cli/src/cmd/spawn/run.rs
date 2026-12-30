//! `bin/tmux-spawn --run AGENT FILE SID MODE ID MESSAGE GATE SHELL NAME
//! PARENT MEMBER ARGS`: the child side inside the new pane. Start the
//! agent with the task as its first prompt, then, for a pane that returns
//! to a shell, run the exit trap. `bin/tmux-spawn` lines 182 to 296.
//!
//! The `lib.sh` helpers the child calls run in Rust: the record writes,
//! the work and turn units and the mission directory.

mod env;
mod finish;
mod host;

use super::create::shell::Shell;
use super::create::{die, native, Fail};
use super::parse::decode_agent_args;
use crate::turn_state::Event;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::Command;
use ta_core::launch::{build_agent_command, full_agent_kind, EnvChange};
use ta_core::launch::{LaunchError, LaunchMode, LaunchRequest};
use ta_store::identity::record_get;
use ta_store::paths::Paths;
use ta_tmux::cmd::Tmux;
use ta_tmux::options;
use ta_tmux::prompt::launch_startup_observer;

/// The positional words after `--run`, `${N:-}` each.
pub struct Run {
    pub agent: OsString,
    pub file: OsString,
    pub sid: OsString,
    pub mode: OsString,
    pub id: OsString,
    pub message: OsString,
    pub gate: OsString,
    pub return_shell: OsString,
    pub name: OsString,
    pub parent: OsString,
    pub member: OsString,
    pub args: Vec<OsString>,
}

/// What the exit trap needs once it is set.
pub struct Child<'a> {
    pub tmux: &'a Tmux,
    pub sh: Shell,
    pub run: Run,
    pub resume_here: bool,
    /// `launch_env_snapshot`, taken before anything was forwarded.
    pub snapshot: Vec<EnvChange>,
}

impl Run {
    fn parse(args: &[OsString]) -> Self {
        let word = |n: usize| args.get(n).cloned().unwrap_or_default();
        let mode = Some(word(4)).filter(|m| !m.is_empty());
        Self {
            agent: word(1),
            file: word(2),
            sid: word(3),
            mode: mode.unwrap_or_else(|| "new".into()),
            id: word(5),
            message: word(6),
            gate: word(7),
            return_shell: Some(word(8))
                .filter(|s| !s.is_empty())
                .unwrap_or("0".into()),
            name: word(9),
            parent: word(10),
            member: word(11),
            args: decode_agent_args(word(12).as_bytes()),
        }
    }
}

/// `tmux set-option -p -t PANE KEY VALUE` under `set -e`.
pub fn set_option(
    tmux: &Tmux,
    pane: &OsStr,
    key: &str,
    value: impl AsRef<OsStr>,
) -> Result<(), Fail> {
    let mut cmd = tmux.command();
    cmd.args(["set-option", "-p", "-t"])
        .arg(pane)
        .arg(key)
        .arg(value);
    exit_of(cmd.status().map_err(|_| 127u8)?)
}

fn exit_of(status: std::process::ExitStatus) -> Result<(), Fail> {
    match status.code() {
        Some(0) => Ok(()),
        Some(code) => Err(code as u8),
        None => Err(128u8.wrapping_add(status.signal().unwrap_or(0) as u8)),
    }
}

/// `${NAME:?message}` or a `set -u` abort, as bash reports them.
fn required(value: Option<OsString>, name: &str, message: &str) -> Result<OsString, Fail> {
    match value.filter(|v| !v.is_empty()) {
        Some(value) => Ok(value),
        None => {
            eprintln!("tmux-spawn: {name}: {message}");
            Err(127)
        }
    }
}

/// `$TMUX_PANE` under `set -u`.
fn self_pane() -> Result<OsString, Fail> {
    match std::env::var_os("TMUX_PANE") {
        Some(pane) => Ok(pane),
        None => {
            eprintln!("tmux-spawn: TMUX_PANE: unbound variable");
            Err(127)
        }
    }
}

/// The script's top level before `--run`: the depth setting is read, then
/// the accounts map from the same snapshot; Codex preferences are not loaded.
fn top_level_homes() -> OsString {
    let mut settings = options::settings(None);
    let key = "@tmux_agents_max_depth";
    let _ = options::get(&mut settings, "TMUX_AGENTS_MAX_DEPTH", key, "2");
    options::codex_homes(None, &mut settings)
}

/// `tmux-spawn --run ...`; `Err` and `Ok` are both the exit status.
pub fn run(tmux: &Tmux, args: &[OsString]) -> Result<(), Fail> {
    let mut sh = Shell::new();
    std::env::remove_var("TMUX_AGENTS_RUST_SCRIPT");
    let homes = top_level_homes();
    let snapshot = env::snapshot();
    let run = Run::parse(args);
    env::forward();
    let forwarded = env::take("TMUX_SPAWN_CODEX_HOMES");
    sh.homes = forwarded.unwrap_or(homes);
    let split = env::take("TMUX_SPAWN_SUB_EXIT").filter(|s| !s.is_empty());
    let mut split_exit = split.unwrap_or_else(|| "keep".into());
    let resume_here = run.gate == "here";
    if resume_here {
        split_exit = "shell".into();
    } else if run.mode == "new" && !run.gate.is_empty() {
        let mut wait = tmux.command();
        exit_of(
            wait.arg("wait-for")
                .arg(&run.gate)
                .status()
                .map_err(|_| 127u8)?,
        )?;
    } else {
        split_exit = "keep".into();
    }
    let child = Child {
        tmux,
        sh,
        run,
        resume_here,
        snapshot,
    };
    if split_exit != "shell" {
        return launch(&child, false);
    }
    let pane = self_pane()?;
    required(Some(child.run.id.clone()), "6", "split agent ID required")?;
    let shell = default_shell(tmux, &pane)?;
    let status = match launch(&child, true) {
        Ok(()) => 0,
        Err(code) => code,
    };
    match finish::finish(&child, &pane, &shell, status) {
        0 => Ok(()),
        code => Err(code),
    }
}

/// `tmux show-options -Av -t PANE default-shell`, global defaults included.
fn default_shell(tmux: &Tmux, pane: &OsStr) -> Result<OsString, Fail> {
    let mut cmd = tmux.command();
    cmd.args(["show-options", "-Av", "-t"])
        .arg(pane)
        .arg("default-shell");
    cmd.stderr(std::process::Stdio::inherit());
    let out = cmd.output().map_err(|_| 127u8)?;
    exit_of(out.status)?;
    Ok(host::trimmed(out.stdout))
}

/// `prompt="$(cat "$file")"; rm -f "$file"`. Bash drops NUL bytes.
fn take_prompt(file: &OsStr) -> Result<OsString, Fail> {
    if file.is_empty() {
        return Ok(OsString::new());
    }
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(err) => {
            let text = err.to_string();
            let text = text.split(" (os error").next().unwrap_or_default();
            eprintln!("cat: {}: {text}", file.to_string_lossy());
            return Err(1);
        }
    };
    let _ = std::fs::remove_file(file);
    let kept: Vec<u8> = bytes.into_iter().filter(|&b| b != 0).collect();
    Ok(host::trimmed(kept))
}

/// Identity, tracking and the work state, before the agent can issue hooks.
fn track(c: &Child, prompt: &mut OsString) -> Result<(), Fail> {
    let (sh, r) = (&c.sh, &c.run);
    if !r.id.is_empty() {
        let pane = self_pane()?;
        native::bind(c.tmux, &pane.to_string_lossy(), &r.id.to_string_lossy())?;
    }
    if !full_agent_kind(&r.agent, &sh.homes) {
        set_option(c.tmux, &self_pane()?, "@tracked", "0")?;
        prompt.clear();
        return Ok(());
    }
    let pane = self_pane()?;
    set_option(c.tmux, &pane, "@tracked", "1")?;
    let pane = pane.to_string_lossy();
    if r.mode == "new" {
        let state = if prompt.is_empty() { "idle" } else { "working" };
        native::work(&pane, "spawn", state)
    } else {
        let id = required(Some(r.id.clone()), "6", "resume agent ID required")?;
        native::work(&pane, "restore", &id.to_string_lossy())
    }
}

/// `build_agent_command AGENT spawn SID MODE`, exported into this process
/// as bash exports it.
fn build(c: &Child) -> Result<Vec<OsString>, Fail> {
    let request = LaunchRequest {
        agent: &c.run.agent,
        launch_mode: LaunchMode::Spawn,
        sid: &c.run.sid,
        resume: c.run.mode == "resume",
        here: c.sh.here().as_os_str(),
        report: &crate::self_exe::self_argv("tmux-agent-report"),
        codex_homes: &c.sh.homes,
    };
    let mut host = host::Host { tmux: c.tmux };
    let built = match build_agent_command(&request, &mut host) {
        Ok(built) => built,
        Err(LaunchError::Die(message)) => return die(message),
        Err(LaunchError::Aborted) => return Err(1),
    };
    env::apply(&built.env);
    Ok(built.argv)
}

/// A Codex worker may write mission claims outside its checkout.
fn mission_dir(c: &Child, argv: &mut Vec<OsString>) -> Result<(), Fail> {
    if argv.first().map(OsString::as_os_str) != Some(OsStr::new("codex")) {
        return Ok(());
    }
    let sessions = Paths::from_env().sessions_dir();
    let role = record_get(&sessions, &c.run.id.to_string_lossy(), b"role");
    if role.as_deref() != Some(b"worker".as_slice()) {
        return Ok(());
    }
    let dir = crate::cmd::mission::mission_directory(None).map_err(|_| 1u8)?;
    if dir.is_dir() {
        argv.extend(["--add-dir".into(), dir.into()]);
    }
    Ok(())
}

/// From the prompt to the agent: `exec` it, or, when the pane returns to
/// a shell, run it as a child and return its status as the trap's.
fn launch(c: &Child, child: bool) -> Result<(), Fail> {
    let mut prompt = take_prompt(&c.run.file)?;
    track(c, &mut prompt)?;
    if !prompt.is_empty() && !c.run.message.is_empty() {
        let pane = self_pane()?;
        let token = c.run.message.to_string_lossy();
        let delivered = Event::Delivered {
            kind: "request",
            token: &token,
        };
        crate::turn_state::event(&pane.to_string_lossy(), &delivered)?;
    }
    if c.run.agent == "codex" {
        std::env::remove_var("CODEX_HOME");
    }
    let mut argv = build(c)?;
    mission_dir(c, &mut argv)?;
    argv.extend(c.run.args.iter().cloned());
    let _ = launch_startup_observer(c.tmux, &c.run.agent, &c.sh.homes, &self_pane()?);
    if !prompt.is_empty() {
        argv.push(prompt);
    }
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..]);
    let _ = std::io::Write::flush(&mut std::io::stdout());
    if !child {
        return Err(exec_failed(&argv[0], &cmd.exec()));
    }
    hold_signals();
    match cmd.status() {
        Ok(status) => exit_of(status),
        Err(err) => Err(exec_failed(&argv[0], &err)),
    }
}

fn exec_failed(program: &OsStr, err: &std::io::Error) -> Fail {
    eprintln!("tmux-spawn: {}: {err}", program.to_string_lossy());
    match err.kind() {
        std::io::ErrorKind::NotFound => 127,
        _ => 126,
    }
}

extern "C" fn ignore(_: libc::c_int) {}

/// Bash waits out the terminal's signals while its child agent runs; a
/// handler, unlike `SIG_IGN`, does not pass on to the child.
fn hold_signals() {
    for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM, libc::SIGQUIT] {
        // SAFETY: the handler is async-signal-safe and does nothing.
        unsafe { libc::signal(signal, ignore as *const () as libc::sighandler_t) };
    }
}
