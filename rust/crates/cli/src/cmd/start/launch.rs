//! `bin/tmux-agents-start`: AGENT and ROLE launches in the current pane or,
//! outside tmux, in a project session; `start chain` and the inner launch
//! it makes. Two rare mixes decline to bash: `start chain` that inherited
//! a `TMUX_START_CHAIN_*` hand-off, and an inner launch outside tmux.
mod agent;
mod chain;
mod claim;
mod host;
mod inner;
mod outside;
mod pick;
mod prepare;
mod record;
mod resume;
mod shell;
mod window;

use super::plan::{self, Agent};
use crate::units::Outcome;
use shell::{die, Ctx, Res};
use std::{
    env,
    ffi::{OsStr, OsString},
    os::unix::ffi::OsStrExt,
    process::ExitCode,
};
use ta_core::{launch::launch_env_names, roles};
use ta_store::identity::record_get;
use ta_tmux::{cmd::Tmux, options};

pub fn run(args: &[OsString]) -> Outcome {
    if let Some(status) = plan::usage_status(args) {
        if status == 0 {
            print!("{}", plan::USAGE);
        } else {
            eprint!("{}", plan::USAGE);
        }
        return Some(ExitCode::from(status as u8));
    }
    let chain_env = env::vars_os().any(|(k, _)| k.as_bytes().starts_with(b"TMUX_START_CHAIN_"));
    let in_tmux = env::var_os("TMUX").is_some_and(|t| !t.is_empty());
    if chain_env && (args[0] == "chain" || !in_tmux) || in_tmux && Tmux::from_env().is_err() {
        return None;
    }
    Some(ExitCode::from(start(args).err().unwrap_or(0)))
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
    let tmux = Tmux::from_env().ok();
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
    if args[0] == "chain" {
        return chain::launch(&mut cx, args, &snapshot);
    }
    let mut agent = parse(&mut cx, args)?;
    if tmux.is_none() {
        return outside::launch(&cx, args, &snapshot);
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

/// The no-`TMUX` form of [`resolve`]: lib.sh with bash's default server.
const RESOLVE: &str = r#"chain_roles_resolve "$1"
v="chain_$1" a="chain_$1_args"
printf '%s\0%s\0%s\0' "${!v}" "${!a}" "$codex_homes"
for r in "${CHAIN_ENV_ROLES[@]}"; do
  for k in "TMUX_AGENTS_CHAIN_$r" "TMUX_AGENTS_CHAIN_${r}_ARGS"; do
    if [ "${!k+x}" = x ]; then printf '=%s\0' "${!k}"; else printf '\0'; fi
  done
done"#;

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
    let Ok(tmux) = Tmux::from_env() else {
        return resolve_lib(cx, role);
    };
    let changes = preferences(&tmux)?;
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

fn resolve_lib(cx: &mut Ctx, role: &str) -> Res<roles::Resolved> {
    let out = cx.lib(RESOLVE, &[OsStr::new(role)])?;
    let mut fields = out.split(|&b| b == 0).map(OsStr::from_bytes);
    let mut next = || fields.next().unwrap_or_default().to_owned();
    let (agent, role_args) = (next(), next());
    cx.codex_homes = next();
    let keys = launch_env_names();
    for key in keys.iter().filter(|k| k.starts_with("TMUX_AGENTS_CHAIN_")) {
        let value = next();
        let value = value.as_bytes().strip_prefix(b"=").map(OsStr::from_bytes);
        cx.set(key, value);
    }
    Ok(roles::Resolved {
        agent,
        source: roles::Source::Default,
        args: role_args,
    })
}
