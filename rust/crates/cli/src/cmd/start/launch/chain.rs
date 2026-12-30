//! `start chain`, lines 56 to 249: parse, pick and resolve the roles, then
//! run the main through the inner launcher in this pane or a new window.
use super::super::plan::{self, Placement};
use super::inner;
use super::shell::{assign, base, die, Ctx, Res, PROGRAM};
use super::window::{self, Place, Window};
use std::{
    ffi::{OsStr, OsString},
    os::unix::{ffi::OsStrExt, process::CommandExt},
    path::PathBuf,
};
use ta_core::roles;

fn os(s: &str) -> &OsStr {
    OsStr::new(s)
}

/// `mktemp "${TMPDIR:-/tmp}/PREFIX.XXXXXX"`.
fn mktemp(prefix: &str) -> Res<PathBuf> {
    let mut dir = std::env::var_os("TMPDIR")
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "/tmp".into());
    dir.push(format!("/{prefix}."));
    for _ in 0..100 {
        let mut path = dir.clone();
        path.push(&ta_core::ids::random_hex12().unwrap_or_default()[..6]);
        let created = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path);
        match created {
            Ok(_) => return Ok(path.into()),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                eprintln!("mktemp: {}: {err}", path.to_string_lossy());
                return Err(1);
            }
        }
    }
    Err(1)
}

/// Removes the file when the launcher exits, as `trap 'rm -f ...' EXIT`.
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

const PICK: &str = r#". "$here/tmux-agents-chain-profile.sh"
chain_profile_pick "$1" || exit 1
printf %s "$chain_pick_name" > "$2""#;

/// `chain_profile_pick`. Its terminal checks need our stdout, so the name
/// comes back through a private file.
fn picker(cx: &Ctx, force: bool) -> Res<OsString> {
    let file = TempFile(mktemp("tmux-agents-pick")?);
    let force = os(if force { "force" } else { "" });
    cx.call(PICK, &[force, file.0.as_os_str()])
        .map_err(|_| 1u8)?;
    let name = std::fs::read(&file.0).unwrap_or_default();
    Ok(OsStr::from_bytes(&name).to_owned())
}

const PREPARE: &str = r#". "$here/tmux-agents-chain-profile.sh"
. "$here/tmux-agents-chain-resume.sh"
dir=$1 profile=$2 target=$3 requested=$4 chain_resume=$5
shift 5
chain_options_parse "$@"
chain_profile_select ${profile:+"$profile"} || die 'could not select chain profile'
if [ -z "$chain_profile_blob" ]; then chain_roles_resolve
else codex_homes="$chain_profile_codex_homes"; fi
[ -d "$dir" ] || die "directory does not exist: $dir"
dir="$(cd "$dir" && pwd)"
prompt="start the chain. You are the main agent. Load the agent-chain skill.
Role snapshot (role, agent, args, source):
$(chain_roles_print '' 1 1)
Explicit choices are for this chain and override instruction-file preferences.
For env/option/default choices, apply applicable CLAUDE.md/AGENTS.md member preferences before spawning. The current agent remains main."
if [ -n "$chain_profile_blob" ]; then
  prompt="$prompt
Named profile $chain_profile_name is an explicit choice for every role."
fi
kind="$chain_main"
if [ "$requested" = 1 ]; then
  if ! chain_resume_validate "$kind" "$chain_resume" "$dir"; then chain_resume=""; fi
fi
full=0
if full_agent_kind "$kind"; then full=1; fi
[ -z "$target" ] || require_tmux
name_kind_for "$kind" >/dev/null || die "unknown agent '$kind': not a configured profile or executable on PATH"
name_dir="$(basename "$dir")"
[ "$dir" != "$HOME" ] || name_dir='~'
name="$(sanitize_name "$(name_kind_for "$kind")")-$(sanitize_name "$name_dir")-main"
printf '%s\0' "$dir" "$kind" "$codex_homes" "$chain_profile_blob" "$prompt" "$chain_resume" "$full" "$name"
for role in "${CHAIN_ROLES[@]}"; do
  chain_role_env "$role" env_key
  value="chain_$role" role_args_key="chain_${role}_args"
  printf '%s\0' "$env_key=${!value}" "${env_key}_ARGS=${!role_args_key}"
done"#;

/// Lines 107 to 175 and 236 to 238, resolved by the shared helpers.
struct Prepared {
    dir: OsString,
    kind: OsString,
    blob: OsString,
    prompt: OsString,
    resume: OsString,
    full: bool,
    name: OsString,
    roles: Vec<OsString>,
}

fn prepare(cx: &mut Ctx, chain: &plan::Chain) -> Res<Prepared> {
    let dir = chain.dir.clone().unwrap_or_else(|| cx.dir.clone());
    let requested = os(if chain.resume.is_some() { "1" } else { "0" });
    let resume = chain.resume.clone().unwrap_or_default();
    let mut args: Vec<OsString> = vec![dir, chain.profile.clone(), chain.target.clone()];
    args.extend([requested.to_owned(), resume]);
    for (role, agent) in &chain.overrides {
        args.extend([format!("--{role}").into(), agent.clone()]);
    }
    let args: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
    let out = cx.lib(PREPARE, &args)?;
    let mut fields = out
        .split(|&b| b == 0)
        .map(|f| OsStr::from_bytes(f).to_owned());
    let mut next = || fields.next().unwrap_or_default();
    let (dir, kind) = (next(), next());
    cx.codex_homes = next();
    let (blob, prompt, resume, full, name) = (next(), next(), next(), next(), next());
    let roles = (0..roles::ROLES.len() * 2).map(|_| next()).collect();
    Ok(Prepared {
        dir,
        kind,
        blob,
        prompt,
        resume,
        full: full == "1",
        name,
        roles,
    })
}

/// Lines 207 to 240: the inner launcher's argv and hand-off environment.
fn inner_argv(cx: &Ctx, p: &Prepared, hand_off: Vec<OsString>) -> Vec<OsString> {
    let mut argv: Vec<OsString> = vec!["env".into()];
    if !p.full {
        argv.push(assign("PATH", &cx.var("PATH").unwrap_or_default()));
        argv.push("env".into());
    }
    if !p.resume.is_empty() {
        argv.push(assign("TMUX_START_CHAIN_RESUME", &p.resume));
        argv.push(assign(
            "CLAUDE_CONFIG_DIR",
            &cx.or_home("CLAUDE_CONFIG_DIR", "/.claude"),
        ));
        argv.push(assign("CODEX_HOME", &cx.or_home("CODEX_HOME", "/.codex")));
    }
    argv.extend(hand_off);
    argv.extend(p.roles.iter().cloned());
    argv.push("TMUX_START_CHAIN_ROLE=main".into());
    argv.push("TMUX_START_NAME_EXACT=1".into());
    argv.push(format!("TMUX_START_CHAIN_WORK={}", u8::from(p.full)).into());
    argv.push(assign("TMUX_START_CODEX_HOMES", &cx.codex_homes));
    let spawn_bin = cx.var("TMUX_SPAWN_BIN").unwrap_or_default();
    argv.push(assign("TMUX_SPAWN_BIN", &spawn_bin));
    let state = cx.or_home("XDG_STATE_HOME", "/.local/state");
    argv.push(assign("XDG_STATE_HOME", &state));
    argv.push(cx.here.join(PROGRAM).into_os_string());
    argv.extend([p.kind.clone(), "--name".into(), p.name.clone(), "--".into()]);
    if p.full {
        argv.push(p.prompt.clone());
    }
    argv
}

/// Lines 212 to 221: a frozen profile in a new window gets its startup
/// identity and status file here.
fn allocate(cx: &Ctx) -> Res<(OsString, TempFile)> {
    let (_, socket) = cx.tmux(&[os("display"), os("-p"), os("#{socket_path}")], true);
    let socket = if socket.is_empty() {
        cx.var("TMUX").unwrap_or_default()
    } else {
        socket
    };
    let body = r#"TMUX="$1" new_agent_id 2>/dev/null"#;
    let Ok(id) = cx.lib_line(body, &[&socket]) else {
        return die("could not allocate chain startup identity");
    };
    Ok((id, TempFile(mktemp("tmux-chain-start")?)))
}

/// Lines 207 to 226: the frozen profile's startup identity and status, or
/// the current pane's markers.
fn hand_off(
    cx: &Ctx,
    p: &Prepared,
    placement: &Placement,
    caller_dir: &OsStr,
) -> Res<(Vec<OsString>, OsString, Option<TempFile>)> {
    let current = *placement == Placement::Current;
    let (mut attempt, mut status) = (OsString::new(), None);
    let mut env = Vec::new();
    if !p.blob.is_empty() {
        if !current {
            let (id, file) = allocate(cx)?;
            (attempt, status) = (id, Some(file));
        }
        let path = status.as_ref().map(|f: &TempFile| f.0.as_os_str());
        env.push(assign("TMUX_START_CHAIN_PROFILE", &p.blob));
        env.push(assign("TMUX_START_CHAIN_STATUS", path.unwrap_or_default()));
        env.push(assign("TMUX_START_CHAIN_ID", &attempt));
    }
    if current {
        env.push("TMUX_START_CHAIN_CURRENT=1".into());
        env.push(assign("TMUX_START_CHAIN_CALLER_DIR", caller_dir));
    }
    Ok((env, attempt, status))
}

pub fn launch(cx: &mut Ctx, args: &[OsString], snapshot: &[(String, Option<OsString>)]) -> Res<()> {
    let mut chain = plan::Chain::parse(&args[1..]).or_else(die)?;
    chain.pick(false, |force| picker(cx, force))?;
    let caller_dir = cx.dir.clone();
    let p = prepare(cx, &chain)?;
    cx.dir.clone_from(&p.dir);
    let placement = chain.placement(cx.nonempty("TMUX"));
    if placement == Placement::Current {
        inner::verify_terminal(cx)?;
    }
    let (hand_off, attempt, status) = hand_off(cx, &p, &placement, &caller_dir)?;
    let argv = inner_argv(cx, &p, hand_off);
    if placement == Placement::Current {
        return exec_here(cx, &argv, &caller_dir);
    }
    let mut name = chain.window.clone();
    for fallback in [base(&p.dir), OsStr::new("root")] {
        if name.is_empty() {
            name = fallback.to_owned();
        }
    }
    let place = match placement {
        Placement::Outside => Place::Outside,
        Placement::Target(target) => Place::Target(target),
        _ => Place::Here,
    };
    let status_path = status.as_ref().map(|f| f.0.clone().into_os_string());
    window::open(
        cx,
        Window {
            argv,
            name,
            place,
            attempt,
            status: status_path.unwrap_or_default(),
            snapshot,
        },
    )
}

/// Lines 246 to 249: `cd "$dir"` then `exec`, with the shell's PWD and OLDPWD.
fn exec_here(cx: &Ctx, argv: &[OsString], caller_dir: &OsStr) -> Res<()> {
    let mut cmd = cx.command(&argv[0]);
    cmd.args(&argv[1..])
        .current_dir(&cx.dir)
        .env("PWD", &cx.dir)
        .env("OLDPWD", caller_dir);
    let err = cmd.exec();
    eprintln!("{PROGRAM}: line 248: {}: {err}", argv[0].to_string_lossy());
    Err(126)
}
