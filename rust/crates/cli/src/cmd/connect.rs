const USAGE: &str = r#"usage: tmux-connect [target] [--as NAME] [--all] [--from PANE] [--popup]
       tmux-connect --from ME codex|claude[@WHERE]|NAME|PANE   (agents)
       tmux-connect --from ME --list                          (agents)

Names this pane (asks if it has no name yet) and links it both ways to
target. Target is a pane name, pane id (%3), or tmux target (1.0).
With no target, pick from the panes in this window (ctrl-a: every
window); the pane under the cursor is tinted and previewed. Run again to
add more links.

  --as NAME     name for this pane
  --all         start the picker on every window, not just this one
  --from PANE   act for PANE instead of the current pane (used by the key binding)
  --popup       wait for Enter before exiting (used by the key binding)
  --list        print the panes in every window you could connect to

With --from and no --popup (an agent asked by the user to connect), it
never prompts: "codex" or "claude" picks the one other pane in this window
running it, and unnamed panes get generated names. codex@WHERE looks
elsewhere: WHERE is a project (codex@stone-age: its name, or part of it)
or a window (codex@2 in this session, codex@work:2). Connecting to an agent
in another window sends it a short notice saying who connected.

option: @tmux_agents_connect_highlight  style for the tinted pane (default bg=colour24)
env:    TMUX_CONNECT_HIGHLIGHT          overrides the tmux option
"#;
mod form;
mod picker;
mod target;

use crate::{fallback::bin_dir, units::Outcome};
use std::{
    env,
    ffi::OsString,
    io::{self, Write},
    process::{Command, ExitCode, Stdio},
};
use ta_tmux::cmd::Tmux;
type Result<T> = std::result::Result<T, u8>;

fn fail<T>(msg: &str) -> Result<T> {
    eprintln!("tmux-connect: {msg}");
    Err(1)
}
fn script() -> String {
    env::var("TMUX_AGENTS_RUST_SCRIPT")
        .unwrap_or_else(|_| bin_dir().join("tmux-connect").display().to_string())
}

// Call the shared registry and identity helpers with the original program name.
fn lib(body: &str, args: &[&str]) -> Result<String> {
    let mut cmd = Command::new("bash");
    cmd.arg("-c")
        .arg(format!(
            r#"set -euo pipefail; . "$1/lib.sh"; shift; {body}"#
        ))
        .arg(script())
        .arg(bin_dir())
        .args(args);
    output(&mut cmd)
}
fn output(cmd: &mut Command) -> Result<String> {
    let out = cmd.stderr(Stdio::inherit()).output().map_err(|_| 127)?;
    if !out.status.success() {
        return Err(out.status.code().unwrap_or(1) as u8);
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .trim_end_matches('\n')
        .to_owned())
}
fn tm(args: &[&str]) -> Result<String> {
    let tmux = Tmux::from_env().map_err(|_| 1)?;
    output(tmux.command().args(args))
}
fn display(p: &str, fmt: &str) -> String {
    tm(&["display-message", "-p", "-t", p, fmt]).unwrap_or_default()
}
#[derive(Default)]
struct Opt<'a> {
    from: &'a str,
    name: &'a str,
    target: &'a str,
    all: bool,
    popup: bool,
    list: bool,
}
pub fn run(args: &[OsString]) -> Outcome {
    let args: Vec<_> = args.iter().map(|a| a.to_str()).collect::<Option<_>>()?;
    // Without TMUX bash may still locate a default server. The adapter
    // requires an explicit socket, so leave this case to the shim.
    if (Tmux::from_env().is_err() && !matches!(args.first(), Some(&"-h" | &"--help")))
        || (matches!(args.first(), Some(&"--rows" | &"--toggle")) && args.len() < 3)
    {
        return None;
    }
    Some(ExitCode::from(dispatch(&args).err().unwrap_or(0)))
}
fn dispatch(args: &[&str]) -> Result<()> {
    match args {
        ["--rows", scope, p, ..] => {
            lib("require_tmux", &[])?;
            print!("{}", picker::rows(scope, p)?);
            return Ok(());
        }
        ["--toggle", prompt, p, ..] => return picker::toggle(prompt, p),
        ["--highlight", rest @ ..] => {
            return picker::highlight(rest.first().copied().unwrap_or(""))
        }
        _ => {}
    }
    let mut o = Opt::default();
    let mut it = args.iter().copied();
    while let Some(arg) = it.next() {
        match arg {
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(());
            }
            "--from" => o.from = it.next().ok_or(1)?,
            "--as" => o.name = it.next().ok_or(1)?,
            "--all" => o.all = true,
            "--popup" => o.popup = true,
            "--list" => o.list = true,
            x if x.starts_with('-') => {
                eprint!("{USAGE}");
                return Err(1);
            }
            _ => o.target = arg,
        }
    }
    finish(&o, connect(&o))
}
fn finish(o: &Opt, result: Result<()>) -> Result<()> {
    if env::var("TMUX_CONNECT_PANES").is_ok_and(|s| !s.is_empty()) {
        picker::clear()
    }
    if result.is_err() && o.popup {
        print!("\npress enter to close ");
        let _ = io::stdout().flush();
        let _ = Command::new("bash")
            .args(["-c", "read -r _ </dev/tty || true"])
            .status();
    }
    result
}
fn connect(o: &Opt) -> Result<()> {
    let me = lib(
        r#"FROM_PANE=$1; require_tmux; ensure_agent_ids; p="$(self_pane)"; require_agent_pane "$p"; echo "$p""#,
        &[o.from],
    )?;
    if o.list {
        return picker::list(&me);
    }
    let agent = !o.from.is_empty() && !o.popup;
    let mut picker = picker::Picker::default();
    let target = match o.target {
        "" if agent => return fail("pass what to connect to: codex, claude, a name or a pane id"),
        "" => match picker.pick(&me, o.all)? {
            Some(t) => t,
            None => return Ok(()),
        },
        t => t.to_owned(),
    };
    if target.is_empty() {
        return fail("nothing selected");
    }
    let peer = if agent {
        target::resolve(&me, &target)?
    } else {
        lib("resolve_pane \"$1\"", &[&target])?
    };
    lib("require_agent_pane \"$1\"", &[&peer])?;
    if peer == me {
        return fail("cannot connect a pane to itself");
    }
    form::name(&me, &peer, o.name, agent)?;
    let msg = lib(
        r#"add_peer "$1" "$2"; add_peer "$2" "$1"; refresh_labels
 echo "connected $(label "$1") <-> $(label "$2")""#,
        &[&me, &peer],
    )?;
    println!("{msg}");
    if o.popup {
        tm(&["display-message", &msg])?;
    }
    notice(&me, &peer);
    Ok(())
}
fn notice(me: &str, peer: &str) {
    let win = "#{session_name}:#{window_index}";
    let here = display(me, win);
    if here == display(peer, win) || !display(peer, "#{@parent}").is_empty() {
        return;
    }
    let cmd = lib("pane_command \"$1\"", &[peer]).unwrap_or_default();
    if !cmd.contains("claude") && !cmd.contains("codex") {
        return;
    }
    let get = |body| lib(body, &[me, peer]).unwrap_or_default();
    let name = get("pane_name \"$1\"");
    let dest = get("pane_name \"$2\"");
    let cmd = get("pane_command \"$1\"");
    let project = get("pane_project \"$1\"");
    let msg = format!(
        "{name} ({cmd}, project {project}, window {here}) is now connected to you, \
         at the user's request. It may send you requests with tmux-ask; \
         you can message it too: tmux-ask --from {dest} {name} ..."
    );
    let _ = Command::new(bin_dir().join("tmux-ask"))
        .args(["--from", me, "--notice", &dest, &msg])
        .stdout(Stdio::null())
        .status();
}
