//! Role selection, the inherited agent and the plain-spawn warning.

use super::{lossy, unknown_agent, Args};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use ta_core::roles::ENV_ROLES;

/// One role's selection row: agent, args and source, and the accounts map
/// it resolved under.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoleRow {
    pub agent: OsString,
    pub args: OsString,
    pub source: String,
    pub homes: OsString,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub agent: OsString,
    pub agent_args: Vec<OsString>,
    pub name: OsString,
    pub homes: OsString,
    pub source: String,
    pub warning: Option<String>,
}

/// `read -r -a` of the first line: words split on space, tab and newline.
fn words(line: &OsStr) -> Vec<OsString> {
    let line = line.as_bytes().split(|&b| b == b'\n').next().unwrap_or(b"");
    let words = line
        .split(|b| matches!(b, b' ' | b'\t'))
        .filter(|w| !w.is_empty());
    words.map(|w| OsString::from_vec(w.to_vec())).collect()
}

/// The role's agent, args, name and accounts for an invocation with
/// `--role`. `full_kind` and `known` take the agent and an accounts map.
pub fn select_role(
    a: &Args,
    row: &RoleRow,
    caller_homes: &OsStr,
    full_kind: impl Fn(&OsStr, &OsStr) -> bool,
    known: impl Fn(&OsStr, &OsStr) -> bool,
) -> Result<Selection, String> {
    let explicit = !a.agent.is_empty();
    let agent = if explicit { &a.agent } else { &row.agent };
    let same = *agent == row.agent;
    let homes: &OsStr = if same { &row.homes } else { caller_homes };
    if explicit && a.role_agent_token && !full_kind(agent, homes) {
        let agent = lossy(agent);
        return Err(format!("unknown role agent '{agent}'; use claude, codex or a configured profile, or quote the task text"));
    }
    if explicit && !a.role_agent_token && !known(agent, homes) {
        return Err(unknown_agent(agent));
    }
    let dropped = explicit && !a.agent_args_given && !same && !row.args.is_empty();
    let source = match (explicit, row.source.as_str()) {
        (true, _) | (_, "explicit") => "positional".to_string(),
        (_, "env") => "chain".to_string(),
        (_, other) => other.to_string(),
    };
    Ok(Selection {
        agent: agent.clone(),
        agent_args: match !a.agent_args_given && same {
            true => words(&row.args),
            false => a.agent_args.clone(),
        },
        name: if a.name_given { &a.name } else { &a.role }.clone(),
        homes: homes.into(),
        source,
        warning: dropped.then(|| {
            format!(
                "tmux-spawn: warning: {} overrides role {}; \
                 role args dropped (pass -- ARGS to supply them)",
                lossy(agent),
                lossy(&a.role)
            )
        }),
    })
}

/// `inherited_agent`: the caller's recorded kind, else `TMUX_AGENTS_KIND`
/// (`claude` under `CLAUDECODE`), a plain or missing Codex kind refined by
/// a mapped `CODEX_HOME`, then the pane's command.
pub fn inherited_agent(
    recorded: OsString,
    env: impl Fn(&str) -> Option<OsString>,
    profile_for_home: impl Fn(&OsStr) -> Option<OsString>,
    pane_command: impl FnOnce() -> Option<OsString>,
    known: impl Fn(&OsStr) -> bool,
) -> Result<OsString, String> {
    let nonempty = |key: &str| env(key).filter(|v| !v.is_empty());
    let mut selected = recorded;
    if selected.is_empty() {
        selected = nonempty("TMUX_AGENTS_KIND").unwrap_or_default();
        if selected.is_empty() && nonempty("CLAUDECODE").is_some() {
            selected = "claude".into();
        }
        if selected.is_empty() || selected == "codex" {
            if let Some(profile) = nonempty("CODEX_HOME").and_then(|h| profile_for_home(&h)) {
                selected = profile;
            }
        }
        if selected.is_empty() {
            let command = pane_command().unwrap_or_default();
            let command = lossy(&command);
            for kind in ["claude", "codex"]
                .into_iter()
                .filter(|k| command.contains(k))
                .take(1)
            {
                selected = kind.into();
            }
        }
    }
    if selected.is_empty() {
        return Err(
            "can't tell which agent you are; pass an agent command or configured Codex profile"
                .into(),
        );
    }
    if !known(&selected) {
        let s = lossy(&selected);
        return Err(format!(
            "unknown inherited agent '{s}': configure its profile or pass an explicit agent"
        ));
    }
    Ok(selected)
}

/// The chain warning for a spawn with neither `--role`, an agent nor
/// `--plain`, inside a chain (a pane `@role` or any chain variable).
pub fn plain_warning(
    a: &Args,
    agent: &OsStr,
    pane_role: &OsStr,
    env: impl Fn(&str) -> Option<OsString>,
) -> Option<String> {
    if !a.role.is_empty() || !a.agent.is_empty() || a.plain {
        return None;
    }
    let set = |key: String| env(&key).is_some_and(|v| !v.is_empty());
    let chain = !pane_role.is_empty()
        || ENV_ROLES.iter().any(|r| {
            set(format!("TMUX_AGENTS_CHAIN_{r}")) || set(format!("TMUX_AGENTS_CHAIN_{r}_ARGS"))
        });
    chain.then(|| format!("tmux-spawn: no --role; inheriting {}. Use --role ROLE to follow chain-config (or --plain to silence)", lossy(agent)))
}
