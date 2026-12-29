//! Lines 529 to 573 and `finish`: track the pane, build and run the agent,
//! then release the identity this launch still owns.
use super::super::plan::Agent;
use super::claim::{agent_id, Claim};
use super::host::Host;
use super::shell::{argv, die, Ctx, Res};
use std::{
    ffi::{OsStr, OsString},
    os::unix::ffi::OsStrExt,
    process::{Command, Stdio},
};
use ta_core::launch::{self, LaunchError, LaunchMode, LaunchRequest};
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
fn track(cx: &Ctx, claim: &Claim, agent: &Agent, sid: &OsStr) -> Res<()> {
    let pane = &claim.pane;
    cx.call(r#"record_set "$1" id "$2""#, &[&claim.agent_id, sid])?;
    let mut sync = cx.command(cx.here.join("tmux-agents-project-sync"));
    super::shell::run_status(sync.args([os("--pane"), pane, sid]));
    set_option(cx, pane, "@member", "0")?;
    if launch::full_agent_kind(&agent.kind, &cx.codex_homes) {
        set_option(cx, pane, "@tracked", "1")?;
        cx.call(r#"agent_start_work "$1" idle"#, &[pane])?;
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
        unsafe { libc::signal(signal, ignore as libc::sighandler_t) };
    }
}

/// Lines 556 to 573. `Ok` is the agent's exit status.
pub fn start(cx: &Ctx, claim: &Claim, agent: &Agent) -> Res<u8> {
    let sid = session_id(agent);
    track(cx, claim, agent, &sid)?;
    let here = cx.here.as_os_str();
    let request = LaunchRequest {
        agent: &agent.kind,
        launch_mode: LaunchMode::Start,
        sid: &sid,
        resume: false,
        here,
        codex_homes: &cx.codex_homes,
    };
    let built = match launch::build_agent_command(&request, &mut Host(cx)) {
        Ok(built) => built,
        Err(LaunchError::Die(message)) => return die(message),
        Err(LaunchError::Aborted) => return Err(1),
    };
    let with_env = |cmd: &mut Command| {
        cx.apply(cmd);
        for (key, value) in &built.env {
            match value {
                Some(value) => cmd.env(key, value),
                None => cmd.env_remove(key),
            };
        }
    };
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

/// `finish` without a chain: clear the identity only while this launch owns it.
pub fn finish(cx: &Ctx, claim: &Claim) -> Res<()> {
    let pane = &claim.pane;
    if agent_id(cx, pane) != claim.agent_id {
        return Ok(());
    }
    let dir = Paths::from_env().sessions_dir();
    let id = claim.agent_id.to_string_lossy();
    let get = |key: &[u8]| {
        OsStr::from_bytes(&identity::record_get(&dir, &id, key).unwrap_or_default()).to_owned()
    };
    let (kind, name, sid) = (get(b"kind"), get(b"name"), get(b"id"));
    let role = cx.must(&argv("show-option -pqv -t", &[pane, os("@role")]), false)?;
    cx.call(r#"clear_agent "$1""#, &[pane])?;
    set_option(cx, pane, "@resume_shell", "1")?;
    cx.call(HINT, &[&kind, &name, &sid, &role])
}
