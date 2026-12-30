//! The Claude half of `build_agent_command`.

use super::command::{joined, FullLaunch, LaunchError, LaunchHost};
use super::EnvChange;
use crate::ids::valid_agent_id;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

/// The `claude` argument vector. Records the pane's agent id first.
pub(super) fn argv(
    launch: &FullLaunch,
    host: &mut impl LaunchHost,
    env: &mut Vec<EnvChange>,
) -> Result<Vec<OsString>, LaunchError> {
    let (request, pane) = (launch.request, &launch.pane);
    if !pane.is_empty() {
        let id = host.pane_agent_id(pane).ok_or(LaunchError::Aborted)?;
        if let Some(id) = id.to_str().filter(|id| valid_agent_id(id)) {
            env.push(("TMUX_AGENTS_ID".into(), Some(id.into())));
            if !host.record_set(id, "codex_preferences", "") {
                return Err(LaunchError::Aborted);
            }
        }
    }
    let mut report = OsString::new();
    for word in request.report {
        report.push(joined(&[OsStr::new("'"), word, OsStr::new("' ")]));
    }
    report.push(joined(&[OsStr::new("--pane '"), pane, OsStr::new("'")]));
    let mut argv: Vec<OsString> = vec!["claude".into()];
    if launch.sub_auto == "on" {
        argv.extend(["--permission-mode".into(), "auto".into()]);
    }
    argv.push("--settings".into());
    argv.push(OsString::from_vec(claude_hooks(report.as_bytes())));
    if request.resume {
        argv.extend(["--resume".into(), request.sid.to_owned()]);
    } else if !request.sid.is_empty() {
        argv.extend(["--session-id".into(), request.sid.to_owned()]);
    }
    Ok(argv)
}

/// The Claude hooks JSON, with `report` spliced in raw as `printf %s` does.
fn claude_hooks(report: &[u8]) -> Vec<u8> {
    const EVENTS: [(&str, &str, &str); 10] = [
        ("Notification", "permission_prompt", "--perm on"),
        (
            "Notification",
            "elicitation_dialog|elicitation_url_dialog",
            "--asking",
        ),
        (
            "Notification",
            "elicitation_complete|elicitation_response",
            "--tool-end",
        ),
        ("ElicitationResult", "", "--tool-end"),
        ("PreToolUse", "", "--tool-start"),
        ("PostToolUse", "", "--tool-end"),
        ("PostToolUseFailure", "", "--tool-end"),
        ("UserPromptSubmit", "", "--turn-start"),
        ("Stop", "", "--turn-end"),
        ("StopFailure", "", "--turn-end"),
    ];
    let mut out = b"{\"hooks\":{".to_vec();
    let mut previous = "";
    for (event, matcher, flag) in EVENTS {
        if event == previous {
            out.push(b',');
        } else {
            if !previous.is_empty() {
                out.extend_from_slice(b"],");
            }
            out.extend_from_slice(format!("\"{event}\":[").as_bytes());
        }
        previous = event;
        out.push(b'{');
        if !matcher.is_empty() {
            out.extend_from_slice(format!("\"matcher\":\"{matcher}\",").as_bytes());
        }
        out.extend_from_slice(b"\"hooks\":[{\"type\":\"command\",\"command\":\"");
        out.extend_from_slice(report);
        out.extend_from_slice(format!(" {flag}\"}}]}}").as_bytes());
    }
    out.extend_from_slice(b"]}}");
    out
}
