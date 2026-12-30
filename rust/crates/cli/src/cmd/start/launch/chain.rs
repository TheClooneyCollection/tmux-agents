//! `start chain`, lines 56 to 249: parse, pick and resolve the roles, then
//! run the main through the inner launcher in this pane or a new window.
use super::super::plan::{self, Placement};
use super::inner;
use super::pick::pick;
use super::prepare::{prepare, Prepared};
use super::shell::{assign, base, die, Ctx, Res, PROGRAM};
use super::window::{self, Place, Window};
use std::{
    ffi::{OsStr, OsString},
    os::unix::{ffi::OsStrExt, process::CommandExt},
    path::PathBuf,
    process::Stdio,
};
use ta_store::identity;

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

/// `TMUX="$socket" tmux ... 2>/dev/null` for `new_agent_id`.
struct At<'a> {
    cx: &'a Ctx,
    socket: OsString,
}

impl identity::Tmux for At<'_> {
    fn run(&mut self, args: &[&[u8]], _quiet: bool) -> std::io::Result<(bool, Vec<u8>)> {
        let mut cmd = self.cx.command("tmux");
        cmd.env("TMUX", &self.socket)
            .args(args.iter().map(|a| OsStr::from_bytes(a)))
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        let out = cmd.output()?;
        Ok((out.status.success(), out.stdout))
    }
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
    let mut at = At { cx, socket };
    let Ok(id) = identity::new_agent_id(&mut at, &crate::adapters::sessions_dir()) else {
        return die("could not allocate chain startup identity");
    };
    Ok((id.into(), TempFile(mktemp("tmux-chain-start")?)))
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

pub fn launch(
    cx: &mut Ctx,
    args: &[OsString],
    snapshot: &[(String, Option<OsString>)],
    inherited: inner::Inner,
) -> Res<()> {
    let mut chain = plan::Chain::parse(&args[1..]).or_else(die)?;
    chain.pick(inherited.frozen.is_some(), |force| pick(cx, force))?;
    let caller_dir = cx.dir.clone();
    let mut p = prepare(cx, &chain)?;
    if chain.resume.is_none() {
        p.resume = inherited.resume;
    }
    cx.dir.clone_from(&p.dir);
    let placement = chain.placement(cx.nonempty("TMUX"));
    if placement == Placement::Current {
        inner::verify_terminal(cx)?;
    }
    let (hand_off, mut attempt, status) = hand_off(cx, &p, &placement, &caller_dir)?;
    if attempt.is_empty() {
        attempt = inherited.attempt_id;
    }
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
            status: status_path.unwrap_or(inherited.status),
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
