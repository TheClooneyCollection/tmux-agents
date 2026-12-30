//! The Codex half of `build_agent_command`, for `codex` and the Codex
//! profiles.

use super::command::{joined, lossy, FullLaunch, LaunchError, LaunchHost};
use super::mcp::{codex_mcp_pins, json_ascii, json_utf8};
use super::EnvChange;
use crate::codex_homes;
use crate::ids::valid_agent_id;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

/// The `codex` argument vector. Saves the launch preferences on the pane's
/// agent record first.
pub(super) fn argv(
    launch: &FullLaunch,
    host: &mut impl LaunchHost,
    env: &mut Vec<EnvChange>,
) -> Result<Vec<OsString>, LaunchError> {
    let request = launch.request;
    let mut codex_home = host.env("CODEX_HOME");
    if request.agent != "codex" {
        let home = codex_homes::home_for(request.codex_homes, request.agent).ok_or_else(|| {
            LaunchError::Die(format!(
                "unknown agent '{}' (claude, codex, or a TMUX_AGENTS_CODEX_HOMES profile)",
                lossy(request.agent)
            ))
        })?;
        env.push(("CODEX_HOME".into(), Some(home.to_owned())));
        codex_home = Some(home.to_owned());
    }
    let notify_id = host
        .pane_agent_id(&launch.pane)
        .ok_or(LaunchError::Aborted)?;
    let snapshot = preferences_json(&launch.preferences);
    let pins = environment_pins(launch, host)?;
    let notify_id = notify_id
        .to_str()
        .filter(|id| valid_agent_id(id))
        .ok_or_else(|| LaunchError::Die("cannot verify Codex launch identity".into()))?
        .to_string();
    if !host.record_set(&notify_id, "codex_preferences", &snapshot) {
        return Err(LaunchError::Die(
            "cannot save Codex launch preferences".into(),
        ));
    }
    let mut codex_env: Vec<OsString> = vec![
        "-c".into(),
        format!("shell_environment_policy.set.TMUX_AGENTS_ID=\"{notify_id}\"").into(),
    ];
    for pin in pins {
        codex_env.push("-c".into());
        codex_env.push(pin.into());
    }
    codex_env.extend(mcp_args(host, codex_home, &notify_id)?);
    for key in [
        "TMUX_AGENTS_PINNED",
        "TMUX_AGENTS_DEPTH",
        "TMUX_AGENTS_KIND",
    ] {
        env.push((key.into(), None));
    }
    Ok(assemble(launch, codex_env, &notify_id))
}

/// The role overrides as a Python `json.dumps` dict.
fn preferences_json(preferences: &[(String, OsString)]) -> String {
    let mut snapshot = String::from("{");
    for (i, (key, value)) in preferences.iter().enumerate() {
        if i > 0 {
            snapshot.push_str(", ");
        }
        json_ascii(key.as_bytes(), &mut snapshot);
        snapshot.push_str(": ");
        json_ascii(value.as_bytes(), &mut snapshot);
    }
    snapshot.push('}');
    snapshot
}

/// The `shell_environment_policy.set` pins for the agent's own shells.
fn environment_pins(
    launch: &FullLaunch,
    host: &impl LaunchHost,
) -> Result<Vec<String>, LaunchError> {
    let mut pins = Vec::new();
    for (key, raw) in [
        ("TMUX_PANE", launch.pane.clone()),
        ("TMUX", host.env("TMUX").unwrap_or_default()),
        (
            "TMUX_AGENTS_CODEX_HOMES",
            launch.request.codex_homes.to_owned(),
        ),
    ] {
        let value = json_utf8(&raw)
            .ok_or_else(|| LaunchError::Die("cannot encode Codex environment".into()))?;
        pins.push(format!("shell_environment_policy.set.{key}={value}"));
    }
    Ok(pins)
}

/// `codex_mcp_pins` over the profile's `config.toml`.
fn mcp_args(
    host: &mut impl LaunchHost,
    codex_home: Option<OsString>,
    notify_id: &str,
) -> Result<Vec<OsString>, LaunchError> {
    let mcp_error = || LaunchError::Die("cannot encode Codex MCP environment".into());
    // `${CODEX_HOME:-$HOME/.codex}` under `set -u`.
    let dir = match codex_home.filter(|h| !h.is_empty()) {
        Some(home) => home,
        None => joined(&[
            &host.env("HOME").ok_or_else(mcp_error)?,
            OsStr::new("/.codex"),
        ]),
    };
    let config = host.read_file(&PathBuf::from(dir).join("config.toml"));
    codex_mcp_pins(
        config.as_deref(),
        host.env("TMUX").as_deref(),
        host.env("TMUX_PANE").as_deref(),
        OsStr::new(notify_id),
    )
    .ok_or_else(mcp_error)
}

/// `codex [resume] [auto review] PINS -c notify=[...] [SESSION_ID]`.
fn assemble(launch: &FullLaunch, codex_env: Vec<OsString>, notify_id: &str) -> Vec<OsString> {
    let request = launch.request;
    let mut notify = OsString::from("notify=[");
    for word in request.report {
        notify.push(joined(&[OsStr::new("\""), word, OsStr::new("\",")]));
    }
    notify.push(format!(
        "\"--agent-id\",\"{notify_id}\",\"--codex-notify\"]"
    ));
    let mut argv: Vec<OsString> = vec!["codex".into()];
    if request.resume {
        argv.push("resume".into());
    }
    if launch.sub_auto == "on" {
        argv.extend(["-c".into(), "approvals_reviewer=\"auto_review\"".into()]);
    }
    argv.extend(codex_env);
    argv.extend(["-c".into(), notify]);
    if request.resume {
        argv.push(request.sid.to_owned());
    }
    argv
}
