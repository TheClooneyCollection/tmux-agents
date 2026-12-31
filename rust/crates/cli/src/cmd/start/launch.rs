//! `bin/tmux-agents-start`: AGENT and ROLE launches in the current pane or,
//! outside tmux, in a project session; `start chain` and the inner launch
//! it makes.
mod agent;
mod chain;
mod claim;
pub(in crate::cmd) mod host;
mod inner;
mod outside;
mod pick;
mod prepare;
mod record;
mod resume;
pub(in crate::cmd) mod shell;
mod window;

use super::plan::{self, Agent};
use crate::units::Outcome;
use shell::{die, Ctx, Res};
use std::{
    env,
    ffi::{OsStr, OsString},
    process::ExitCode,
};
use ta_core::{launch::launch_env_names, roles};
use ta_store::identity::record_get;
use ta_tmux::{cmd::Tmux, options};

pub fn run(args: &[OsString]) -> Outcome {
    if let Some(status) = plan::usage_status(args) {
        if status == 0 {
            print!("{}", help(args));
        } else {
            eprint!("{}", help(args));
        }
        return Some(ExitCode::from(status as u8));
    }
    Some(ExitCode::from(start(args).err().unwrap_or(0)))
}

fn help(args: &[OsString]) -> String {
    let chain = args.first().is_some_and(|a| a == "chain");
    crate::cmd::chain_args::start::help(chain)
}

fn on_path(program: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|dir| {
        let dir = if dir.as_os_str().is_empty() {
            ".".into()
        } else {
            dir
        };
        dir.join(program)
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

fn start(args: &[OsString]) -> Res<()> {
    if !on_path("tmux") {
        return die("tmux not found");
    }
    let tmux = match Tmux::from_env() {
        Ok(t) => Some(t),
        Err(e) if env::var_os("TMUX").is_some_and(|v| !v.is_empty()) => return die(e.to_string()),
        Err(_) => None,
    };
    if let Some(t) = &tmux {
        t.require_tmux().or_else(die)?;
    }
    let snapshot: Vec<_> = launch_env_names()
        .into_iter()
        .map(|k| {
            let v = env::var_os(&k);
            (k, v)
        })
        .collect();
    let mut settings = options::settings(None);
    let homes = options::codex_homes(None, &mut settings);
    let homes = env::var_os("TMUX_START_CODEX_HOMES").unwrap_or(homes);
    let exact = env::var_os("TMUX_START_NAME_EXACT").is_some_and(|v| v == "1");
    let mut cx = Ctx::new(homes, exact);
    let mut inner = inner::Inner::from_env(&mut cx)?;
    if (!inner.attempt_id.is_empty() || !inner.status.is_empty())
        && !inner
            .attempt_id
            .to_str()
            .is_some_and(ta_core::ids::valid_agent_id)
    {
        return die("invalid chain startup identity");
    }
    if args[0] == "chain" {
        return chain::launch(&mut cx, args, &snapshot, inner);
    }
    let mut agent = parse(&mut cx, args)?;
    if tmux.is_none() {
        return outside::launch(&cx, args, &snapshot, inner);
    }
    inner.apply(&mut agent);
    claim::launch(&mut cx, agent, &mut inner)
}

/// Lines 132 to 175: resolve a role, parse the launcher options, check the kind.
fn parse(cx: &mut Ctx, args: &[OsString]) -> Res<Agent> {
    let mut failed = None;
    let dir = cx.dir.clone();
    let exact = cx.exact;
    let parsed = Agent::parse(&args[0], &args[1..], &dir, exact, |role| {
        resolve(cx, role).map_err(|code| {
            failed = Some(code);
            String::new()
        })
    });
    let agent = match (parsed, failed) {
        (_, Some(code)) => return Err(code),
        (Err(message), None) => return die(message),
        (Ok(agent), None) => agent,
    };
    let homes = cx.codex_homes.clone();
    agent
        .check_kind(|kind| crate::cmd::chain_profile::known(kind, &homes))
        .or_else(die)?;
    Ok(agent)
}

/// `load_codex_preferences` in the launcher's first lib.sh call: the role
/// variables a trusted pane's record pins.
fn preferences(tmux: &Tmux) -> Res<Vec<roles::EnvChange>> {
    let Some(id) = crate::cmd::chain_profile::trusted(tmux) else {
        return Ok(vec![]);
    };
    let dir = crate::adapters::sessions_dir();
    let get = |key: &[u8]| record_get(&dir, &id, key).unwrap_or_default();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let (snapshot, kind) = (text(&get(b"codex_preferences")), text(&get(b"kind")));
    let changes = roles::codex_preferences(&snapshot, &kind).or_else(die)?;
    Ok(changes.unwrap_or_default())
}

/// `chain_roles_resolve ROLE`, with the Codex preferences it exports and
/// the Codex homes it resolves again.
fn resolve(cx: &mut Ctx, role: &str) -> Res<roles::Resolved> {
    // `trusted_pane` fails without a `TMUX` socket, so nothing is loaded.
    let changes = match Tmux::from_env() {
        Ok(tmux) => preferences(&tmux)?,
        Err(_) => vec![],
    };
    let mut settings = options::settings(None);
    let homes = options::codex_homes(None, &mut settings);
    let read = |key: &str| match changes.iter().find(|(k, _)| k == key) {
        Some((_, v)) => v.clone().map(OsString::from),
        None => cx.var(key),
    };
    let known = |a: &OsStr| crate::cmd::chain_profile::known(a, &homes);
    let none = roles::Overrides::new();
    let rows = roles::resolve(&[role], &none, read, &mut settings, known).or_else(die)?;
    let row = rows.into_values().next().ok_or(1u8)?;
    for (key, value) in &changes {
        cx.set(key, value.as_deref().map(OsStr::new));
    }
    cx.codex_homes = homes;
    Ok(roles::Resolved {
        source: roles::Source::Default,
        ..row
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handoff_is_consumed_before_parsing_a_chain() {
        let mut cx = Ctx::new(OsString::new(), false);
        cx.set("TMUX_START_CHAIN_ID", Some(OsStr::new("a123456789abc")));
        cx.set("TMUX_START_CHAIN_RESUME", Some(OsStr::new("old")));
        let inherited = inner::Inner::from_env(&mut cx).unwrap();
        assert_eq!(inherited.resume, "old");
        assert_eq!(inherited.attempt_id, "a123456789abc");
        assert!(cx.var("TMUX_START_CHAIN_ID").is_none());
        assert_eq!(
            chain::launch(&mut cx, &["chain".into(), "--bad".into()], &[], inherited),
            Err(1)
        );
    }
}
