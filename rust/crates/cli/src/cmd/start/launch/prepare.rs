//! `start chain` PREPARE (M151 T97e4): `chain_profile_select` or
//! `chain_roles_resolve`, the directory, the prompt, `--main-resume`
//! validation, the main's kind and name, and the role hand-off.
use super::super::plan;
use super::resume;
use super::shell::{base, die, Ctx, Res, PROGRAM};
use crate::cmd::chain_profile::{known, trusted};
use std::{
    ffi::{OsStr, OsString},
    io::{self, Write},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::Path,
};
use ta_core::{
    codex_homes,
    config::active::{self, Active},
    kv, launch, roles,
    settings::Settings,
};
use ta_tmux::{cmd::Tmux, options};

const HEAD: &[u8] =
    b"start the chain. You are the main agent. Load the agent-chain skill.\nRole snapshot (role, agent, args, source):\n";
const TAIL: &[u8] =
    b"Explicit choices are for this chain and override instruction-file preferences.\nFor env/option/default choices, apply applicable CLAUDE.md/AGENTS.md member preferences before spawning. The current agent remains main.";
const DENIED: &str =
    "permission denied connecting to the tmux server; retry with stdin or one quoted argument, or use narrow escalation if the sandbox requires it";

/// Lines 107 to 175 and 236 to 238, resolved.
pub struct Prepared {
    pub dir: OsString,
    pub kind: OsString,
    pub blob: OsString,
    pub prompt: OsString,
    pub resume: OsString,
    pub full: bool,
    pub name: OsString,
    pub roles: Vec<OsString>,
}

/// One role as bash holds it: agent, args and source.
struct Row {
    agent: Vec<u8>,
    args: Vec<u8>,
    source: Vec<u8>,
}

fn os(b: &[u8]) -> &OsStr {
    OsStr::from_bytes(b)
}

fn stderr(text: &[u8]) {
    let _ = io::stderr().write_all(text);
}

/// `die 'could not select chain profile'` after a helper's own message.
fn unselected(message: &[u8]) -> u8 {
    if !message.is_empty() {
        stderr(&[b"chain profile: ", message, b"\n"].concat());
    }
    eprintln!("{PROGRAM}: could not select chain profile");
    1
}

/// `[ -n "${TMUX:-}" ] && require_tmux`.
fn require_in(tmux: Option<&Tmux>) -> Res<()> {
    tmux.map_or(Ok(()), |t| t.require_tmux().or_else(die))
}

/// `require_tmux`; outside tmux, plain `tmux` reaches the default server.
fn require_tmux(cx: &Ctx, tmux: Option<&Tmux>) -> Res<()> {
    if tmux.is_some() {
        return require_in(tmux);
    }
    let mut cmd = cx.command("tmux");
    let Ok(out) = cmd
        .arg("list-sessions")
        .stdin(std::process::Stdio::null())
        .output()
    else {
        return die("tmux not found");
    };
    if out.status.success() {
        return Ok(());
    }
    let error = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned();
    if error.contains("Operation not permitted") || error.contains("Permission denied") {
        return die(DENIED);
    }
    die("no tmux server running")
}

/// `chain_profile_select [PROFILE]` with the `--ROLE` overrides.
fn select<L: FnMut() -> Vec<u8>>(
    chain: &plan::Chain,
    tmux: Option<&Tmux>,
    settings: &mut Settings<L>,
) -> Res<Option<Active>> {
    require_in(tmux)?;
    let mut argv = vec![b"select".to_vec()];
    if !chain.profile.is_empty() {
        argv.push(chain.profile.as_bytes().to_vec());
    }
    let selection = crate::cmd::config::catalog::catalog(&argv).map_err(|e| {
        stderr(&e.stderr);
        unselected(b"")
    })?;
    let Some((name, rows)) = active::split_selection(&selection) else {
        return Ok(None);
    };
    // Outside tmux the selection reads no tmux settings.
    let mut none = Settings::new(Vec::new);
    let homes = match tmux {
        Some(_) => options::codex_homes(None, settings),
        None => options::codex_homes(None, &mut none),
    };
    let rows = active::rows(&rows).map_err(|m| unselected(&m))?;
    require_in(tmux)?;
    let known = |a: &[u8]| known(os(a), &homes);
    active::check_agents(&rows, known).map_err(|m| unselected(&m))?;
    let mut picked = Active::from_rows(&name, rows, homes.as_bytes());
    let overrides = roles::ROLES.map(|r| {
        let value = chain.overrides.get(r).map(|v| v.as_bytes());
        value.unwrap_or_default().to_vec()
    });
    picked
        .apply_overrides(&overrides, known, stderr)
        .map_err(|m| unselected(&m))?;
    let random = active::random().map_err(|e| {
        stderr(&[&e[..], b"\n"].concat());
        unselected(b"")
    })?;
    picked.freeze(random).map(Some).map_err(|m| unselected(&m))
}

/// `load_codex_preferences`: the role variables a trusted pane's record pins.
fn preferences(tmux: Option<&Tmux>) -> Res<Vec<roles::EnvChange>> {
    let Some(id) = tmux.and_then(trusted) else {
        return Ok(vec![]);
    };
    let data = std::fs::read(crate::adapters::sessions_dir().join(id)).unwrap_or_default();
    let fields = kv::any_fields(&data);
    let get = |key: &[u8]| {
        let value = fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_slice());
        std::str::from_utf8(value.unwrap_or_default()).unwrap_or("")
    };
    let changes = roles::codex_preferences(get(b"codex_preferences"), get(b"kind"));
    changes.map(Option::unwrap_or_default).or_else(die)
}

/// `chain_roles_resolve` for every role; sets `$codex_homes`.
fn resolve<L: FnMut() -> Vec<u8>>(
    cx: &mut Ctx,
    chain: &plan::Chain,
    tmux: Option<&Tmux>,
    settings: &mut Settings<L>,
) -> Res<Vec<Row>> {
    let changes = preferences(tmux)?;
    let homes = options::codex_homes(None, settings);
    let read = |key: &str| match changes.iter().find(|(k, _)| k == key) {
        Some((_, v)) => v.clone().map(OsString::from),
        None => cx.var(key),
    };
    let known = |a: &OsStr| known(a, &homes);
    let mut resolved = roles::resolve(&[], &chain.overrides, read, settings, known).or_else(die)?;
    cx.codex_homes = homes;
    let rows = roles::ROLES.iter().map(|role| {
        let r = resolved.remove(role).unwrap_or_else(|| unreachable!());
        let source = r.source.as_str().as_bytes().to_vec();
        Row {
            agent: r.agent.into_vec(),
            args: r.args.into_vec(),
            source,
        }
    });
    Ok(rows.collect())
}

/// `$PWD` as bash keeps it: the inherited value when it names the cwd.
fn pwd() -> Vec<u8> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let real = cwd.canonicalize().ok();
    std::env::var_os("PWD")
        .filter(|p| p.as_bytes().starts_with(b"/") && Path::new(p).canonicalize().ok() == real)
        .unwrap_or_else(|| cwd.into_os_string())
        .into_vec()
}

/// `$(cd "$dir" && pwd)`: `cd -L`'s spelling, else the physical path.
fn absolute(dir: &[u8]) -> Option<Vec<u8>> {
    let full = match dir.starts_with(b"/") {
        true => dir.to_vec(),
        false => [&pwd()[..], b"/", dir].concat(),
    };
    let mut out = Vec::new();
    for part in full
        .split(|&b| b == b'/')
        .filter(|p| !p.is_empty() && *p != b".")
    {
        if part != b".." {
            out.extend([b"/", part].concat());
            continue;
        }
        if !out.is_empty() && !Path::new(os(&out)).is_dir() {
            let real = Path::new(os(dir)).canonicalize().ok()?;
            return Some(real.into_os_string().into_vec());
        }
        out.truncate(out.iter().rposition(|&b| b == b'/').unwrap_or(0));
    }
    Some(if out.is_empty() { b"/".to_vec() } else { out })
}

/// The main's prompt with the `chain_roles_print '' 1 1` snapshot.
fn prompt(rows: &[Row], profile: &[u8]) -> Vec<u8> {
    let mut prompt = HEAD.to_vec();
    for (role, r) in roles::ROLES.iter().zip(rows) {
        let args = if r.args.is_empty() { b"-" } else { &r.args[..] };
        let fields = [role.as_bytes(), &r.agent, args, &r.source];
        prompt.extend(fields.join(&b'\t'));
        prompt.push(b'\n');
    }
    prompt.extend(TAIL);
    if !profile.is_empty() {
        prompt.extend(
            [
                b"\nNamed profile ",
                profile,
                b" is an explicit choice for every role.",
            ]
            .concat(),
        );
    }
    prompt
}

/// `sanitize_name`, byte for byte.
fn sanitize(name: &[u8]) -> Vec<u8> {
    let keep = |b: u8| b.is_ascii_alphanumeric() || b"._~-".contains(&b);
    name.iter()
        .map(|&b| if keep(b) { b } else { b'-' })
        .collect()
}

/// `<name_kind_for KIND>-<project>-main`, after the kind check.
fn main_name(cx: &Ctx, kind: &OsStr, dir: &OsStr) -> Res<OsString> {
    if !known(kind, &cx.codex_homes) {
        let kind = kind.to_string_lossy();
        return die(format!(
            "unknown agent '{kind}': not a configured profile or executable on PATH"
        ));
    }
    let profile = kind != "claude" && kind != "codex";
    let profile = profile && codex_homes::home_for(&cx.codex_homes, kind).is_some();
    let prefix = if profile { OsStr::new("codex") } else { kind };
    // `basename`: the directory is absolute with no trailing slash.
    let project = match dir.as_bytes() {
        _ if Some(dir) == cx.var("HOME").as_deref() => OsStr::new("~"),
        b"/" => dir,
        _ => base(dir),
    };
    let name = [sanitize(prefix.as_bytes()), sanitize(project.as_bytes())].join(&b'-');
    Ok(OsString::from_vec([&name[..], b"-main"].concat()))
}

/// The selected or resolved rows, the profile blob and name.
fn roles<L: FnMut() -> Vec<u8>>(
    cx: &mut Ctx,
    chain: &plan::Chain,
    tmux: Option<&Tmux>,
    settings: &mut Settings<L>,
) -> Res<(Vec<Row>, Vec<u8>, Vec<u8>)> {
    let Some(picked) = select(chain, tmux, settings)? else {
        return Ok((resolve(cx, chain, tmux, settings)?, vec![], vec![]));
    };
    cx.codex_homes = OsString::from_vec(picked.codex_homes);
    let rows = picked.rows.into_iter().map(|r| Row {
        agent: r.agent,
        args: r.args,
        source: r.source,
    });
    Ok((rows.collect(), picked.blob, picked.name))
}

pub fn prepare(cx: &mut Ctx, chain: &plan::Chain) -> Res<Prepared> {
    let tmux = Tmux::from_env().ok();
    let mut settings = options::settings(None);
    let (rows, blob, profile) = roles(cx, chain, tmux.as_ref(), &mut settings)?;
    let dir = chain.dir.clone().unwrap_or_else(|| cx.dir.clone());
    if !Path::new(&dir).is_dir() {
        return die(format!(
            "directory does not exist: {}",
            dir.to_string_lossy()
        ));
    }
    let Some(dir) = absolute(dir.as_bytes()).map(OsString::from_vec) else {
        return die(format!("cd: {}: Permission denied", dir.to_string_lossy()));
    };
    let prompt = OsString::from_vec(prompt(&rows, &profile));
    let kind = OsString::from_vec(rows[0].agent.clone());
    let mut resume = chain.resume.clone().unwrap_or_default();
    if chain.resume.is_some() && !resume::validate(cx, &kind, &resume, &dir) {
        resume.clear();
    }
    let full = launch::full_agent_kind(&kind, &cx.codex_homes);
    if !chain.target.is_empty() {
        require_tmux(cx, tmux.as_ref())?;
    }
    let name = main_name(cx, &kind, &dir)?;
    let mut env = Vec::new();
    for (role, r) in roles::ROLES.iter().zip(&rows) {
        let key = roles::role_env(role);
        env.push(OsString::from_vec(
            [key.as_bytes(), b"=", &r.agent].concat(),
        ));
        env.push(OsString::from_vec(
            [key.as_bytes(), b"_ARGS=", &r.args].concat(),
        ));
    }
    let blob = OsString::from_vec(blob);
    Ok(Prepared {
        dir,
        kind,
        blob,
        prompt,
        resume,
        full,
        name,
        roles: env,
    })
}
