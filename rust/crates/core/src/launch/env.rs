//! The launch environment snapshot, shell quoting, launch warnings and the
//! startup observer.

use super::{full_agent_kind, EnvChange};
use crate::roles::ENV_ROLES;
use std::ffi::{OsStr, OsString};

/// The variables a launcher or `build_agent_command` changes, in
/// `launch_env_snapshot` order.
pub fn launch_env_names() -> Vec<String> {
    let mut names: Vec<String> = [
        "PATH",
        "CODEX_HOME",
        "CLAUDECODE",
        "TMUX_SPAWN_BIN",
        "TMUX_AGENTS_SUB_AUTO",
        "TMUX_AGENTS_KIND",
        "TMUX_AGENTS_ID",
        "TMUX_AGENTS_PINNED",
        "TMUX_AGENTS_DEPTH",
        "TMUX_AGENTS_CODEX_HOMES",
    ]
    .map(String::from)
    .to_vec();
    for role in ENV_ROLES {
        names.push(format!("TMUX_AGENTS_CHAIN_{role}"));
        names.push(format!("TMUX_AGENTS_CHAIN_{role}_ARGS"));
    }
    names
}

/// `launch_env_snapshot`. Applying the result in order is
/// `launch_env_restore`: present values (including empty ones) are
/// exported again, absent ones unset.
pub fn launch_env_snapshot(get: impl Fn(&str) -> Option<OsString>) -> Vec<EnvChange> {
    launch_env_names()
        .into_iter()
        .map(|name| {
            let value = get(&name);
            (name, value)
        })
        .collect()
}

/// Bash 3.2 `printf %q`.
pub fn shell_quote(value: &[u8]) -> Vec<u8> {
    if value.is_empty() {
        return b"''".to_vec();
    }
    let mut out = Vec::with_capacity(value.len() + 2);
    if value.iter().any(|&b| b < 0x20 || b == 0x7f) {
        out.extend_from_slice(b"$'");
        for &b in value {
            match b {
                0x07 => out.extend_from_slice(b"\\a"),
                0x08 => out.extend_from_slice(b"\\b"),
                0x1b => out.extend_from_slice(b"\\E"),
                0x0c => out.extend_from_slice(b"\\f"),
                b'\n' => out.extend_from_slice(b"\\n"),
                b'\r' => out.extend_from_slice(b"\\r"),
                b'\t' => out.extend_from_slice(b"\\t"),
                0x0b => out.extend_from_slice(b"\\v"),
                b'\\' => out.extend_from_slice(b"\\\\"),
                b'\'' => out.extend_from_slice(b"\\'"),
                b if b < 0x20 || b == 0x7f => {
                    out.extend_from_slice(format!("\\{b:03o}").as_bytes())
                }
                b => out.push(b),
            }
        }
        out.push(b'\'');
        return out;
    }
    for (i, &b) in value.iter().enumerate() {
        if b" \t\n'\"\\|&;()<>!{}*[?]^$`,".contains(&b) || (b == b'#' && i == 0) {
            out.push(b'\\');
        }
        out.push(b);
    }
    out
}

/// The roles `warn_launch_hooks` names in its relaunch hint.
const CHAIN_ROLES: [&str; 7] = [
    "main",
    "designer",
    "interface",
    "worker",
    "reviewer",
    "runner",
    "researcher",
];

/// `warn_launch_hooks TRACKED LAUNCH_HOOKS NAME ROLE`: the warning line
/// with its newline, when a tracked pane has no verified launch hooks.
pub fn warn_launch_hooks(tracked: &str, launch_hooks: &str, name: &[u8], role: &str) -> Vec<u8> {
    if tracked != "1" || launch_hooks == "1" {
        return Vec::new();
    }
    let mut out = b"WARNING: launch hooks not verified; needs-you may stay set after an answer. Relaunch with: ".to_vec();
    if CHAIN_ROLES.contains(&role) {
        out.extend_from_slice(format!("tmux-agents start {role} --name ").as_bytes());
        out.extend_from_slice(&shell_quote(name));
        out.extend_from_slice(b" -- <resume arguments>\n");
    } else {
        out.extend_from_slice(b"tmux-agents start <agent> --name ");
        out.extend_from_slice(&shell_quote(name));
        out.extend_from_slice(b" --exact -- <resume arguments>\n");
    }
    out
}

/// `warn_missing_role TRACKED ROLE NAME`.
pub fn warn_missing_role(tracked: &str, role: &str, name: &[u8]) -> Vec<u8> {
    if tracked != "1" || !role.is_empty() {
        return Vec::new();
    }
    let mut out = b"WARNING: no role assigned; set it with: tmux-agents role ROLE --from ".to_vec();
    out.extend_from_slice(&shell_quote(name));
    out.push(b'\n');
    out
}

/// `claude_trust_dialog`: Claude's folder trust selector is on screen.
pub fn claude_trust_dialog(screen: &str) -> bool {
    screen.contains("Accessing workspace:") && screen.contains("Yes, I trust this folder")
}

/// `launch_startup_observer`'s command after `nohup`, or `None` for kinds
/// without folder trust: the startup script beside the launcher, else this
/// binary's `startup` unit. `pid` is the launching shell's `$$`.
pub fn startup_observer_args(
    here: &OsStr,
    kind: &OsStr,
    homes: &OsStr,
    pane: &OsStr,
    agent_id: &OsStr,
    pid: u32,
) -> Option<Vec<OsString>> {
    if !full_agent_kind(kind, homes) {
        return None;
    }
    let bin = std::path::Path::new(here);
    let mut argv = crate::exe::words(bin, "tmux-agents-startup.sh", &["startup"]);
    argv.extend([pane, agent_id].map(OsStr::to_owned));
    argv.extend([pid.to_string().into(), kind.to_owned()]);
    Some(argv)
}
