use crate::adapters::native::Live;
use crate::{cmd::peers::Adapter, units::Outcome};
use std::{
    env,
    ffi::OsString,
    path::Path,
    process::{Command, ExitCode, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
use ta_core::json::{dumps, Value};
use ta_tmux::{
    cmd::Tmux,
    options,
    panes::{Error, Result},
};
mod bindings;
mod display;
mod live;
pub(super) mod module;
const HOST: Adapter = Adapter("tmux-agents");
const PID: &str = "@tmux_agents_chip_pid";
const FORMAT: &str = "status-format[0]";
pub(super) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
/// `tmux-NAME` (this binary or its test stub) as a quoted shell line.
fn line(name: &str) -> String {
    crate::self_exe::self_line(name)
}
fn tm(args: &[&str]) -> Result<String> {
    let o = ta_tmux::cmd::command()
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
    ta_tmux::cmd::command()
        .args(args)
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim_end_matches('\n')
                .into()
        })
        .unwrap_or_default()
}
/// `list`: each registered agent's name, kind and cwd.
fn names() -> ExitCode {
    let root = crate::adapters::native::state_registry();
    match ta_store::registry::names(&root, &mut Live::server()) {
        Ok(names) => {
            let mut out = String::new();
            for row in names {
                out.push_str(&row.join("\t"));
                out.push('\n');
            }
            let _ = crate::out::write(out.as_bytes());
            ExitCode::SUCCESS
        }
        Err(e) => {
            crate::adapters::native::registry_error(e);
            ExitCode::FAILURE
        }
    }
}

pub(super) fn launch(args: &[OsString], mode: &str) -> Outcome {
    if mode == "list" {
        return Some(names());
    }
    let mut c = match mode {
        "attach" | "run" | "mcp" | "migrate" => {
            let mut c = module::command(mode);
            c.args(&args[1..]);
            c
        }
        _ => {
            let sub = if mode == "resume" { "status" } else { mode };
            let mut c = crate::self_exe::self_exe(&format!("tmux-agents-{sub}"));
            c.args(&args[1..]);
            c
        }
    };
    use std::os::unix::process::CommandExt;
    let err = c.exec();
    eprintln!("tmux-agents: {err}");
    std::process::exit(127)
}
pub fn run(args: &[OsString]) -> Outcome {
    let mode = args.first()?.to_str()?;
    let arg = args.get(1).map(|a| a.to_str()).unwrap_or(Some(""))?;
    match mode {
        "rust" => Some(crate::retired::rust_command()),
        "--prefix-d" => HOST.finish(prefix()),
        "--alert" => HOST.finish(alert(
            arg,
            args.get(2).and_then(|s| s.to_str()).unwrap_or(""),
        )),
        "--status" => HOST.finish({
            let (text, res) = display::status(&mut live::Live(&mut options::settings(None)));
            out!("{text}");
            res
        }),
        "--chip-ensure" => HOST.finish(ensure()),
        "--codex-pins" if env::var_os("TMUX").is_none_or(|s| s.is_empty()) => {
            Some(ExitCode::FAILURE)
        }
        "--codex-pins" | "--shell-binding" | "--chip" | "--chip-layout" | "--chip-daemon"
        | "--sweep-closed" => {
            let guard = require_tmux();
            HOST.finish(guard.and_then(|_| {
                match mode {
                    "--codex-pins" => bindings::pins(arg),
                    "--shell-binding" => bindings::install(),
                    "--chip-layout" => bindings::layout(matches!(arg, "" | "on")),
                    "--chip-daemon" => bindings::daemon(),
                    "--sweep-closed" => sweep(),
                    _ => display::chip(&mut live::Live(&mut options::settings(None)), None)
                        .map(|s| out!("{s}")),
                }
            }))
        }
        _ => super::cli::dispatch(args),
    }
}
/// `tmux-agents --chip-layout on` in process; its errors go to stderr.
pub fn layout_on() -> std::result::Result<(), u8> {
    match HOST.finish(require_tmux().and_then(|()| bindings::layout(true))) {
        Some(code) if code == ExitCode::SUCCESS => Ok(()),
        _ => Err(1),
    }
}
fn sweep() -> Result<()> {
    let dir = crate::adapters::sessions_dir();
    let dir = dir.as_path();
    if !dir.is_dir() {
        return Ok(());
    }
    ta_tmux::lifecycle::sweep_closed(
        dir,
        || {
            let registry = dir.with_file_name("registry");
            let panes = ta_store::registry::sweep(&registry, &mut Live::server());
            let panes = panes
                .map_err(crate::adapters::native::registry_error)
                .ok()?;
            Some(panes.into_iter().map(String::into_bytes).collect())
        },
        now,
    )
    .map_err(|e| {
        eprintln!("{e}");
        Error::Fail
    })
}
pub(super) fn require_tmux() -> Result<()> {
    Tmux::from_env_or_plain().require_tmux().map_err(Error::Die)
}

fn prefix() -> Result<()> {
    let at = get("@tmux_agents_prefix_at")?;
    quiet(&["set-option", "-gu", "@tmux_agents_prefix_at"]);
    outln!(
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
        &format!("{} --chip-daemon", line("tmux-agents")),
    ])
    .map(drop)
}
fn ensure() -> Result<()> {
    if !alive(&get(PID)?) {
        start()?
    }
    Ok(())
}
pub(super) const KEYS: &str = r#"Picker keys:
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
