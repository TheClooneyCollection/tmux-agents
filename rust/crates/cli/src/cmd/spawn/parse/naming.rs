//! The interface preamble, names, warnings and the resolution line.

use super::{has_space, lossy, Args};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use ta_core::names::{format_given_name, name_for, unique_name, NameError};

/// The interface brief's first line (`interface_preamble`, without its newline).
pub fn interface_preamble(mission: &str) -> String {
    let (tag, arg) = match mission {
        "" => ("interface".to_string(), String::new()),
        m => (format!("{m} interface"), format!(" --mission {m}")),
    };
    format!("[{tag}] Load agent-chain. Dispatch, don't implement: spawn helpers with tmux-spawn --role ROLE{arg}: a worker per part, each in its own worktree; reviewer and runners as the project's gates require. Never commit directly on main. No pane prose; report only via tmux-agent-report or tmux-ask. End your turn immediately after dispatch.")
}

/// An interface's non-empty task starts with the preamble line.
pub fn with_preamble(role: &OsStr, mission: &OsStr, task: &OsStr) -> OsString {
    if role != "interface" || task.is_empty() {
        return task.into();
    }
    let mut out = interface_preamble(&lossy(mission)).into_bytes();
    out.push(b'\n');
    out.extend_from_slice(task.as_bytes());
    OsString::from_vec(out)
}

/// The warning for one multi-word value after `--` with no task, once stdin
/// has been read.
pub fn separator_warning(a: &Args) -> Option<&'static str> {
    let [arg] = a.agent_args.as_slice() else {
        return None;
    };
    let old = a.agent_args_given && a.task.is_empty() && a.message_file.is_empty();
    (old && !arg.as_bytes().starts_with(b"-") && has_space(arg)).then_some(
        "tmux-spawn: warning: arguments after -- go to the agent; this looks like old task text. \
         Supply task text separately as positional text, stdin or --message-file.",
    )
}

pub fn check_sub_exit(value: &OsStr) -> Result<(), String> {
    match value.as_bytes() {
        b"shell" | b"keep" => Ok(()),
        _ => Err(format!(
            "sub_exit must be shell or keep (got '{}')",
            lossy(value)
        )),
    }
}

/// `[ "$depth" -lt "$MAX_DEPTH" ]`, or the `die` text when it fails.
pub fn check_depth(depth: &str, max: &str) -> Result<(), String> {
    match (depth.trim().parse::<i64>(), max.trim().parse::<i64>()) {
        (Ok(d), Ok(m)) if d < m => Ok(()),
        _ => Err(format!(
            "spawn depth limit ({max}) reached; do this task yourself"
        )),
    }
}

/// Where a name is made: naming kind, caller directory, `$HOME` and the
/// resolved name format setting.
pub struct Naming<'a> {
    pub kind: &'a str,
    pub cwd: &'a str,
    pub home: &'a str,
    pub format: Option<&'a str>,
}

/// The new agent's name: mission before the implicit role name, a given
/// name formatted, else the next automatic name. `taken` feeds `name_for`;
/// `live` feeds `unique_name`.
pub fn spawn_name<S: AsRef<str>>(
    n: &Naming,
    a: &Args,
    name: &str,
    taken: &[S],
    live: impl Fn(&str) -> bool,
) -> Result<String, NameError> {
    let mission = lossy(&a.mission);
    if !mission.is_empty() && !a.name_given {
        let base = name_for(n.kind, n.cwd, n.home, taken);
        let prefix = base
            .rsplit_once('-')
            .map_or(base.as_str(), |(head, _)| head);
        let id = mission.strip_prefix('M').unwrap_or(&mission);
        let role = if name.is_empty() {
            String::new()
        } else {
            format!("-{name}")
        };
        return Ok(unique_name(&format!("{prefix}-m{id}{role}"), live));
    }
    if name.is_empty() {
        return Ok(name_for(n.kind, n.cwd, n.home, taken));
    }
    let given = format_given_name(n.kind, n.cwd, n.home, name, a.exact, n.format)?;
    Ok(unique_name(&given, live))
}

/// `finish_spawn`'s resolution line, without its newline.
pub fn resolution_line(role: &OsStr, agent: &OsStr, args: &[OsString], source: &str) -> Vec<u8> {
    let role: &[u8] = if role.is_empty() {
        b"none"
    } else {
        role.as_bytes()
    };
    let mut out = [b"role=", role, b" agent=", agent.as_bytes(), b" args=\""].concat();
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            out.push(b' ');
        }
        out.extend_from_slice(arg.as_bytes());
    }
    out.extend_from_slice(format!("\" source={source}").as_bytes());
    out
}
