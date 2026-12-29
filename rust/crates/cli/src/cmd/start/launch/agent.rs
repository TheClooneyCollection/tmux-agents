//! Lines 529 to 573 and `finish`: track the pane, build and run the agent,
//! then release the identity this launch still owns.
use super::super::plan::Agent;
use super::claim::{agent_id, Claim};
use super::host::Host;
use super::inner::Inner;
use super::shell::{argv, die, Ctx, Res, PROGRAM};
use std::{
    ffi::{OsStr, OsString},
    os::unix::ffi::OsStrExt,
    process::{Command, Stdio},
};
use ta_core::launch::{self, Launch, LaunchError, LaunchMode, LaunchRequest};
use ta_store::{identity, paths::Paths};

fn os(s: &str) -> &OsStr {
    OsStr::new(s)
}

/// A new Claude conversation ID unless the arguments choose a session.
fn session_id(agent: &Agent) -> OsString {
    let explicit = agent.args.iter().any(|a| {
        let a = a.as_bytes();
        matches!(
            a,
            b"--resume" | b"-r" | b"--continue" | b"-c" | b"--session-id"
        ) || a.starts_with(b"--resume=")
            || a.starts_with(b"--session-id=")
    });
    if agent.kind != "claude" || explicit {
        return OsString::new();
    }
    let generated = Command::new("uuidgen")
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| o.stdout)
        .or_else(|| std::fs::read("/proc/sys/kernel/random/uuid").ok())
        .unwrap_or_default();
    super::shell::trimmed(generated.to_ascii_lowercase())
}

fn set_option(cx: &Ctx, pane: &OsStr, key: &str, value: &str) -> Res<()> {
    cx.must(
        &argv("set-option -p -t", &[pane, os(key), os(value)]),
        false,
    )
    .map(drop)
}

/// Lines 529 to 555: the session ID, project sync, tracking and labels.
fn track(cx: &Ctx, claim: &Claim, agent: &Agent, sid: &OsStr, work: bool) -> Res<()> {
    let pane = &claim.pane;
    cx.call(r#"record_set "$1" id "$2""#, &[&claim.agent_id, sid])?;
    let mut sync = cx.command(cx.here.join("tmux-agents-project-sync"));
    super::shell::run_status(sync.args([os("--pane"), pane, sid]));
    set_option(cx, pane, "@member", "0")?;
    if launch::full_agent_kind(&agent.kind, &cx.codex_homes) {
        set_option(cx, pane, "@tracked", "1")?;
        let state = os(if work { "working" } else { "idle" });
        cx.call(r#"agent_start_work "$1" "$2""#, &[pane, state])?;
    } else {
        set_option(cx, pane, "@tracked", "0")?;
    }
    cx.call("registry sync; refresh_labels", &[])
}

extern "C" fn ignore(_: libc::c_int) {}

/// Let the agent take terminal signals; `finish` still runs afterwards.
fn hold_signals() {
    for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM, libc::SIGQUIT] {
        // SAFETY: the handler is async-signal-safe and does nothing; exec
        // restores the default disposition in the agent.
        unsafe { libc::signal(signal, ignore as *const () as libc::sighandler_t) };
    }
}

fn build(cx: &Ctx, agent: &Agent, sid: &OsStr, resume: bool) -> Res<Launch> {
    let request = LaunchRequest {
        agent: &agent.kind,
        launch_mode: LaunchMode::Start,
        sid,
        resume,
        here: cx.here.as_os_str(),
        codex_homes: &cx.codex_homes,
    };
    match launch::build_agent_command(&request, &mut Host(cx)) {
        Ok(built) => Ok(built),
        Err(LaunchError::Die(message)) => die(message),
        Err(LaunchError::Aborted) => Err(1),
    }
}

const DELIVER: &str = r#". "$here/tmux-agents-chain-resume.sh"
chain_resume_deliver "$1" "$2" "$3""#;

/// Lines 559 to 570: the resumed chain's ordered delivery or the brief,
/// then the bootstrap's ready signal.
fn hand_over(
    cx: &Ctx,
    claim: &Claim,
    agent: &mut Agent,
    inner: &mut Inner,
    with_env: &dyn Fn(&mut Command),
) -> Res<()> {
    if !inner.resume.is_empty() && agent.kind == "claude" {
        let prompt = match (&inner.brief, agent.args.first()) {
            (brief, _) if !brief.is_empty() => brief.clone(),
            (_, first) => first.cloned().unwrap_or_default(),
        };
        let mut cmd = cx.lib_command(DELIVER, &[&claim.pane, &claim.agent_id, &prompt]);
        with_env(&mut cmd);
        inner.delivery = cmd.stdin(Stdio::null()).spawn().ok();
        if inner.frozen.is_none() {
            agent.args.clear();
        }
    } else if !inner.brief.is_empty() {
        agent.args.push(inner.brief.clone());
    }
    if !inner.status.is_empty() {
        write_status(&inner.status, "ready\n")?;
        inner.status.clear();
    }
    inner.pending = false;
    Ok(())
}

fn write_status(path: &OsStr, text: &str) -> Res<()> {
    std::fs::write(path, text).map_err(|err| {
        eprintln!("{PROGRAM}: {}: {err}", path.to_string_lossy());
        1
    })
}

/// Lines 529 to 573. `Ok` is the agent's exit status.
pub fn start(cx: &Ctx, claim: &Claim, agent: &mut Agent, inner: &mut Inner) -> Res<u8> {
    let resume = !inner.resume.is_empty();
    let sid = if resume {
        inner.resume.clone()
    } else {
        session_id(agent)
    };
    track(cx, claim, agent, &sid, inner.work)?;
    let built = build(cx, agent, &sid, resume)?;
    let with_env = |cmd: &mut Command| {
        cx.apply(cmd);
        for (key, value) in &built.env {
            match value {
                Some(value) => cmd.env(key, value),
                None => cmd.env_remove(key),
            };
        }
    };
    hand_over(cx, claim, agent, inner, &with_env)?;
    let here = cx.here.as_os_str();
    let id = agent_id(cx, &claim.pane);
    let pid = std::process::id();
    if let Some(observer) =
        launch::startup_observer_args(here, &agent.kind, &cx.codex_homes, &claim.pane, &id, pid)
    {
        let mut cmd = Command::new("nohup");
        with_env(cmd.args(observer));
        let _ = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    hold_signals();
    let mut cmd = Command::new(&built.argv[0]);
    cmd.args(&built.argv[1..]).args(&agent.args);
    with_env(&mut cmd);
    Ok(super::shell::run_status(&mut cmd))
}

const HINT: &str = r#"print_top_level_resume_hint "$1" "$2" "$3" "$4""#;

/// The hint, run from the chain's directory when the caller started elsewhere.
fn hint(cx: &Ctx, inner: &Inner, args: &[&OsStr]) -> Res<()> {
    if inner.caller_dir.is_empty() || inner.caller_dir == cx.dir {
        return cx.call(HINT, args);
    }
    let hint = cx.lib_line(HINT, args)?;
    if hint.is_empty() {
        return Ok(());
    }
    let prefix = b"Resume this session with: ";
    let rest = hint
        .as_bytes()
        .strip_prefix(prefix)
        .unwrap_or(hint.as_bytes());
    let mut out =
        b"Resume this session with: sh -c 'cd \"$1\" && shift && exec \"$@\"' sh '".to_vec();
    for &b in cx.dir.as_bytes() {
        match b {
            b'\'' => out.extend_from_slice(b"'\\''"),
            _ => out.push(b),
        }
    }
    out.extend_from_slice(b"' ");
    out.extend_from_slice(rest);
    out.push(b'\n');
    std::io::Write::write_all(&mut std::io::stdout(), &out).map_err(|_| 1)
}

/// `finish`: stop the delivery, then clear the identity only while this
/// launch owns it. A frozen launch that never started drops its record.
pub fn finish(cx: &Ctx, claim: &Claim, inner: &mut Inner) -> Res<()> {
    if let Some(mut child) = inner.delivery.take() {
        // SAFETY: kill takes no pointers; the child has not been reaped.
        unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
        let _ = child.wait();
    }
    let pane = &claim.pane;
    let dir = Paths::from_env().sessions_dir();
    if agent_id(cx, pane) == claim.agent_id {
        let id = claim.agent_id.to_string_lossy();
        let get = |key: &[u8]| {
            OsStr::from_bytes(&identity::record_get(&dir, &id, key).unwrap_or_default()).to_owned()
        };
        let (kind, name, sid) = (get(b"kind"), get(b"name"), get(b"id"));
        let role = cx.must(&argv("show-option -pqv -t", &[pane, os("@role")]), false)?;
        cx.call(r#"clear_agent "$1""#, &[pane])?;
        set_option(cx, pane, "@resume_shell", "1")?;
        if !inner.pending {
            hint(cx, inner, &[&kind, &name, &sid, &role])?;
        }
    }
    if inner.pending {
        let _ = std::fs::remove_file(dir.join(&claim.agent_id));
    }
    if !inner.status.is_empty() {
        write_status(&inner.status, "failed\n")?;
    }
    Ok(())
}
