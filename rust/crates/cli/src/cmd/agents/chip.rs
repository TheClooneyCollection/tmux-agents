use crate::{cmd::peers::Adapter, units::Outcome};
use std::{
    env,
    ffi::OsString,
    path::Path,
    process::{Command, ExitCode, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
use ta_core::json::{dumps, Style, Value};
use ta_tmux::{
    options,
    panes::{Error, Result},
};
mod bindings;
mod display;
const HOST: Adapter = Adapter("tmux-agents");
const PID: &str = "@tmux_agents_chip_pid";
const FORMAT: &str = "status-format[0]";
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn here() -> String {
    let mut dir = crate::fallback::bin_dir();
    if dir.is_relative() {
        dir = env::current_dir().unwrap_or_default().join(dir)
    }
    dir.display().to_string()
}
fn tm(args: &[&str]) -> Result<String> {
    let o = Command::new("tmux")
        .args(args)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|_| Error::Fail)?;
    if !o.status.success() {
        return Err(Error::Fail);
    }
    Ok(String::from_utf8_lossy(&o.stdout)
        .trim_end_matches('\n')
        .into())
}
fn set(k: &str, v: &str) -> Result<()> {
    tm(&["set-option", "-g", k, v]).map(drop)
}
fn get(k: &str) -> Result<String> {
    tm(&["show-options", "-gqv", k])
}
fn quiet(args: &[&str]) -> String {
    Command::new("tmux")
        .args(args)
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim_end_matches('\n')
                .into()
        })
        .unwrap_or_default()
}
fn launch(args: &[OsString], mode: &str) -> Outcome {
    let mut c = match mode {
        "list" => HOST.command("agents_module --exec core names"),
        "attach" | "run" | "mcp" => {
            let mut c = HOST.command(r#"agents_module --exec "$@""#);
            c.args(args);
            c
        }
        _ => {
            let sub = if mode == "resume" { "status" } else { mode };
            let mut c = Command::new(format!("{}/tmux-agents-{sub}", here()));
            c.args(&args[1..]);
            c
        }
    };
    use std::os::unix::process::CommandExt;
    // A successful exec never returns to main for tracing.
    crate::trace::record("agents", true);
    let err = c
        .env_remove("TMUX_AGENTS_RUST_SCRIPT")
        .env_remove("TMUX_AGENTS_RUST_DIR")
        .exec();
    eprintln!("tmux-agents: {err}");
    std::process::exit(127)
}
pub fn run(args: &[OsString]) -> Outcome {
    let mode = args.first()?.to_str()?;
    // A legacy symlink may lack the adjacent lib.sh needed by Adapter.
    if !crate::fallback::bin_dir().join("lib.sh").is_file() {
        return None;
    }
    let arg = args.get(1).map(|a| a.to_str()).unwrap_or(Some(""))?;
    if matches!(
        mode,
        "attach" | "run" | "list" | "mcp" | "board" | "--status"
    ) && HOST.call("require_python3", &[]).is_err()
    {
        return Some(ExitCode::FAILURE);
    }
    match mode {
        "attach" | "run" | "list" | "mcp" | "resume" | "status" | "role" | "ci" | "open"
        | "board" | "start" | "chain-config" | "chain-profile" | "main-sequence" | "chain"
        | "mission" => launch(args, mode),
        "-h" | "--help" => {
            print!("{HELP}");
            Some(ExitCode::SUCCESS)
        }
        "--prefix-d" => HOST.finish(prefix()),
        "--alert" => HOST.finish(alert(
            arg,
            args.get(2).and_then(|s| s.to_str()).unwrap_or(""),
        )),
        "--status" => HOST.finish(display::status()),
        "--chip-ensure" => HOST.finish(ensure()),
        "--codex-pins" if env::var_os("TMUX").is_none_or(|s| s.is_empty()) => {
            Some(ExitCode::FAILURE)
        }
        "--codex-pins" | "--shell-binding" | "--chip" | "--chip-layout" | "--chip-daemon"
        | "--sweep-closed" => {
            let guard = if mode == "--chip" {
                "require_python3; require_tmux"
            } else {
                "require_tmux"
            };
            HOST.finish(HOST.call(guard, &[]).and_then(|_| match mode {
                "--codex-pins" => pins(arg),
                "--shell-binding" => bindings::install(),
                "--chip-layout" => bindings::layout(matches!(arg, "" | "on")),
                "--chip-daemon" => bindings::daemon(),
                "--sweep-closed" => sweep(),
                _ => display::chip(None, &mut options::settings(None)).map(|s| print!("{s}")),
            }))
        }
        _ => None,
    }
}
fn sweep() -> Result<()> {
    let dir = HOST.call("sessions_dir", &[])?;
    let dir = Path::new(&dir);
    if !dir.is_dir() {
        return Ok(());
    }
    ta_tmux::lifecycle::sweep_closed(
        dir,
        || {
            let registry = dir.with_file_name("registry");
            HOST.call(r#"agents_module core sweep "$1""#, &[registry.to_str()?])
                .ok()
                .map(|s| s.lines().map(|l| l.as_bytes().to_vec()).collect())
        },
        now,
    )
    .map_err(|e| {
        eprintln!("{e}");
        Error::Fail
    })
}
fn pins(kind: &str) -> Result<()> {
    let pane = env::var("TMUX_PANE").unwrap_or_default();
    if !ta_core::state::valid_pane(pane.as_bytes()) {
        return Err(Error::Fail);
    }
    let id = HOST.call(r#"ensure_agent_id "$1" "" wrapper"#, &[&pane])?;
    let homes = options::codex_homes(None, &mut options::settings(None));
    for (key, v) in [
        ("TMUX", env::var("TMUX").unwrap_or_default()),
        ("TMUX_PANE", pane),
        ("TMUX_AGENTS_ID", id.clone()),
        (
            "TMUX_AGENTS_CODEX_HOMES",
            homes.to_string_lossy().into_owned(),
        ),
        (
            "TMUX_AGENTS_KIND",
            if kind.is_empty() { "codex" } else { kind }.into(),
        ),
    ] {
        println!(
            "-c\nshell_environment_policy.set.{key}={}",
            dumps(&Value::String(v), Style::Default)
        );
    }
    if HOST
        .command(r#"codex_mcp_pins "$1""#)
        .arg(id)
        .status()
        .is_ok_and(|s| s.success())
    {
        Ok(())
    } else {
        Err(Error::Fail)
    }
}
fn prefix() -> Result<()> {
    let at = get("@tmux_agents_prefix_at")?;
    quiet(&["set-option", "-gu", "@tmux_agents_prefix_at"]);
    println!(
        "{}",
        if at
            .parse::<u64>()
            .is_ok_and(|t| now().saturating_sub(t) <= 2)
        {
            "abort"
        } else {
            "put(d)"
        }
    );
    Ok(())
}
fn alert(session: &str, name: &str) -> Result<()> {
    let prefix = format!(
        "{}-",
        options::get(
            &mut options::settings(None),
            "TMUX_AGENTS_PREFIX",
            "@tmux_agents_session_prefix",
            "agents"
        )
        .to_string_lossy()
    );
    if !session.starts_with(&prefix) {
        return Ok(());
    }
    let name = if name.is_empty() { "?" } else { name };
    for c in tm(&["list-clients", "-F", "#{client_name}"])
        .unwrap_or_default()
        .split_whitespace()
    {
        if !tm(&["display-message", "-p", "-c", c, "#{session_name}"])
            .unwrap_or_default()
            .starts_with(&prefix)
        {
            tm(&[
                "display-message",
                "-c",
                c,
                "-d",
                "5000",
                &format!("agent {name} needs you (prefix + a)"),
            ])?;
        }
    }
    Ok(())
}
fn alive(pid: &str) -> bool {
    pid.parse::<i32>()
        .is_ok_and(|p| unsafe { libc::kill(p, 0) == 0 })
}
fn start() -> Result<()> {
    tm(&[
        "run-shell",
        "-b",
        &format!("'{}/tmux-agents' --chip-daemon", here()),
    ])
    .map(drop)
}
fn ensure() -> Result<()> {
    if !alive(&get(PID)?) {
        start()?
    }
    Ok(())
}
const HELP: &str = r#"usage: tmux-agents [--client NAME]

Lists sub agents and persistent shells with a live preview.
Bound to prefix + a.

Commands: run AGENT [ARGS...], attach [--input] NAME, list, mcp (stdio), status, resume, role ROLE [--from ME], ci [--watch] [REF], open NAME [--from ME], board [--current-all|--running|--projects] [--all] [--watch [SECS]], start AGENT, start chain, chain-config, chain-profile, chain (project picker),
          main-sequence (configured project session group), mission (project records).
mcp, run, attach: Experimental: tested with stub agents; behaviour may change.
Run tmux-agents COMMAND --help for its flags.

  enter   open it: hidden agents in a popup (prefix + d closes), others jump
  ctrl-o  jump to it full screen (prefix + L jumps back)
  ctrl-x  dismiss (close its subtree)
  ctrl-d  clean up wholly done or exited subtrees (asks first)
  ctrl-a  toggle between sub agents and every named pane
  ctrl-t  toggle between this window and all windows
  ctrl-r  refresh

Settings (environment overrides option):
  retention: option @tmux_agents_resume_days, env TMUX_AGENTS_RESUME_DAYS (7 days)
  preview: option @tmux_agents_preview_secs, env TMUX_AGENTS_PREVIEW_SECS (0.5 seconds)
  blink: option @tmux_agents_blink_secs, env TMUX_AGENTS_BLINK_SECS (60 seconds)
  animation: option @tmux_agents_chip_fps (10 frames per second)
  sessions: option @tmux_agents_session_prefix, env TMUX_AGENTS_PREFIX (agents)
"#;
