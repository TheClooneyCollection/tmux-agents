//! `build_agent_command`: the request, host and result types and the
//! shared start of every launch.

use super::{agent_executable, claude, codex, full_agent_kind, EnvChange};
use crate::roles::ENV_ROLES;
use std::ffi::{OsStr, OsString};
use std::path::Path;

/// The second argument of `build_agent_command`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchMode {
    Spawn,
    Start,
}

/// `build_agent_command KIND spawn|start [SESSION_ID] [new|resume]` and the
/// caller globals it reads.
pub struct LaunchRequest<'a> {
    pub agent: &'a OsStr,
    pub launch_mode: LaunchMode,
    pub sid: &'a OsStr,
    /// The fourth argument is `resume`; anything else launches new.
    pub resume: bool,
    /// The directory put first on the agent's `PATH` (bash's `$here`).
    pub here: &'a OsStr,
    /// `tmux-agent-report` as words: the hooks and Codex notify run it.
    pub report: &'a [OsString],
    /// `$codex_homes`, already resolved.
    pub codex_homes: &'a OsStr,
}

/// What `build_agent_command` reads and writes outside its own variables.
pub trait LaunchHost {
    /// The process environment before the launch.
    fn env(&self, key: &str) -> Option<OsString>;
    /// `[ -f PATH ] && [ -x PATH ]`.
    fn is_executable_file(&self, path: &Path) -> bool;
    /// `settings_get sub_auto TMUX_AGENTS_SUB_AUTO @tmux_agents_sub_auto on`.
    fn sub_auto(&mut self) -> OsString;
    /// `$(pane_agent_id PANE)`; `None` when tmux fails.
    fn pane_agent_id(&mut self, pane: &OsStr) -> Option<OsString>;
    /// `record_set ID KEY VALUE`; `false` on failure.
    fn record_set(&mut self, id: &str, key: &str, value: &str) -> bool;
    /// The contents of a readable regular file, else `None`.
    fn read_file(&mut self, path: &Path) -> Option<Vec<u8>>;
    /// `tmux set-option -p -t PANE @launch_hooks 1`; `false` on failure.
    fn set_launch_hooks(&mut self, pane: &OsStr) -> bool;
}

/// A built launch: `agent_command` and the environment changes, in order.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Launch {
    pub argv: Vec<OsString>,
    pub env: Vec<EnvChange>,
}

/// How `build_agent_command` fails.
#[derive(Debug, PartialEq, Eq)]
pub enum LaunchError {
    /// `die MESSAGE`.
    Die(String),
    /// A `set -e` abort with no message of its own.
    Aborted,
}

/// What the Claude and Codex halves of `build_agent_command` share.
pub(super) struct FullLaunch<'a> {
    pub request: &'a LaunchRequest<'a>,
    /// `$TMUX_PANE`, empty when unset.
    pub pane: OsString,
    /// The `sub_auto` setting, `off` for `start`.
    pub sub_auto: OsString,
    /// The explicit role overrides, in `ENV_ROLES` order.
    pub preferences: Vec<(String, OsString)>,
}

pub(super) fn lossy(value: &OsStr) -> String {
    value.to_string_lossy().into_owned()
}

pub(super) fn joined(parts: &[&OsStr]) -> OsString {
    let mut out = OsString::new();
    for part in parts {
        out.push(part);
    }
    out
}

/// `build_agent_command`: the agent's argument vector and the environment
/// the child runs with. Records and `@launch_hooks` are written through
/// `host` in the bash order, so a failure leaves the same state behind.
pub fn build_agent_command(
    request: &LaunchRequest,
    host: &mut impl LaunchHost,
) -> Result<Launch, LaunchError> {
    let mut env = Vec::<EnvChange>::new();

    // `printf -v PATH '%s:%s' "$here" "$PATH"` fails under `set -u`.
    let old_path = host.env("PATH").ok_or(LaunchError::Aborted)?;
    let mut path = joined(&[request.here, OsStr::new(":"), &old_path]);
    let spawn_bin = host.env("TMUX_SPAWN_BIN").filter(|b| !b.is_empty());
    if let Some(bin) = &spawn_bin {
        path = joined(&[bin, OsStr::new(":"), &path]);
    }
    env.push(("PATH".into(), Some(path.clone())));

    if !full_agent_kind(request.agent, request.codex_homes) {
        return executable_launch(request, host, &path, spawn_bin.as_deref(), env);
    }
    let launch = full_launch(request, host, &mut env);
    let argv = if request.agent == "claude" {
        claude::argv(&launch, host, &mut env)?
    } else {
        codex::argv(&launch, host, &mut env)?
    };
    if !launch.pane.is_empty() && !host.set_launch_hooks(&launch.pane) {
        return Err(LaunchError::Aborted);
    }
    Ok(Launch { argv, env })
}

/// An agent that is a plain executable on `path`.
fn executable_launch(
    request: &LaunchRequest,
    host: &impl LaunchHost,
    path: &OsStr,
    spawn_bin: Option<&OsStr>,
    mut env: Vec<EnvChange>,
) -> Result<Launch, LaunchError> {
    let agent = request.agent;
    if request.resume {
        return Err(LaunchError::Die(format!(
            "cannot resume '{}': no conversation adapter",
            lossy(agent)
        )));
    }
    let executable = agent_executable(agent, spawn_bin, path, |p| host.is_executable_file(p))
        .ok_or_else(|| {
            LaunchError::Die(format!(
                "unknown agent '{}': not an executable on PATH",
                lossy(agent)
            ))
        })?;
    env.push(("TMUX_AGENTS_KIND".into(), Some(agent.to_owned())));
    for key in ["TMUX_AGENTS_ID", "TMUX_AGENTS_PINNED", "CLAUDECODE"] {
        env.push((key.into(), None));
    }
    Ok(Launch {
        argv: vec![executable],
        env,
    })
}

/// The environment every full agent launch shares, and what it read.
fn full_launch<'a>(
    request: &'a LaunchRequest<'a>,
    host: &mut impl LaunchHost,
    env: &mut Vec<EnvChange>,
) -> FullLaunch<'a> {
    // Explicit role overrides, without promoting option or default values.
    let mut preferences: Vec<(String, OsString)> = Vec::new();
    for role in ENV_ROLES {
        let key = format!("TMUX_AGENTS_CHAIN_{role}");
        let value = host.env(&key).unwrap_or_default();
        env.push((key.clone(), Some(value.clone())));
        preferences.push((key.clone(), value));
        let key = format!("{key}_ARGS");
        if let Some(value) = host.env(&key) {
            env.push((key.clone(), Some(value.clone())));
            preferences.push((key, value));
        }
    }
    env.push((
        "TMUX_AGENTS_CODEX_HOMES".into(),
        Some(request.codex_homes.to_owned()),
    ));
    let sub_auto = match request.launch_mode {
        LaunchMode::Spawn => host.sub_auto(),
        LaunchMode::Start => "off".into(),
    };
    for key in ["CLAUDECODE", "TMUX_AGENTS_PINNED", "TMUX_AGENTS_ID"] {
        env.push((key.into(), None));
    }
    FullLaunch {
        request,
        pane: host.env("TMUX_PANE").unwrap_or_default(),
        sub_auto,
        preferences,
    }
}
