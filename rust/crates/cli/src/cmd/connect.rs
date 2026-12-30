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

use super::peers::Adapter;
use crate::{adapters, fallback::bin_dir, units::Outcome};
use std::{
    env,
    ffi::OsString,
    io::{self, Write},
    process::{Command, ExitCode, Stdio},
};
use ta_store::identity;
use ta_tmux::{
    cmd::Tmux,
    panes::{Env, Error, Panes},
};
type Result<T> = std::result::Result<T, u8>;
type P<'a> = Panes<'a, Adapter>;
const PROGRAM: &str = "tmux-connect";

fn fail<T>(msg: &str) -> Result<T> {
    eprintln!("{PROGRAM}: {msg}");
    Err(1)
}
fn script() -> String {
    env::var("TMUX_AGENTS_RUST_SCRIPT")
        .unwrap_or_else(|_| bin_dir().join(PROGRAM).display().to_string())
}
// A lib.sh die prints with the program name; other failures already spoke.
fn ok<T>(result: ta_tmux::panes::Result<T>) -> Result<T> {
    result.or_else(|e| match e {
        Error::Die(msg) => fail(&msg),
        Error::Fail => Err(1),
    })
}
fn panes<'a>(tmux: &'a Tmux, from: &str) -> P<'a> {
    Panes::new(tmux, Adapter(PROGRAM), Env::from_env(PROGRAM, from))
}
fn require(tmux: &Tmux) -> Result<()> {
    tmux.require_tmux().or_else(|msg| fail(&msg))
}
// `pane_command`: the foreground command; a failed query fails the caller.
fn pane_command(tmux: &Tmux, pane: &str) -> Result<String> {
    let args = [
        "display-message",
        "-p",
        "-t",
        pane,
        "#{pane_current_command}",
    ];
    output(tmux.command().args(args).stderr(Stdio::null()))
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
            let tmux = Tmux::from_env().map_err(|_| 1)?;
            require(&tmux)?;
            print!("{}", picker::rows(&mut panes(&tmux, ""), scope, p)?);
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
        if let Ok(tty) = std::fs::File::open("/dev/tty") {
            use io::BufRead;
            let _ = io::BufReader::with_capacity(1, tty).read_until(b'\n', &mut Vec::new());
        }
    }
    result
}
fn connect(o: &Opt) -> Result<()> {
    let tmux = Tmux::from_env().map_err(|_| 1)?;
    let p = &mut panes(&tmux, o.from);
    require(&tmux)?;
    identity::ensure_agent_ids(&mut adapters::Real(&tmux), &adapters::sessions_dir(), None)
        .map_err(|e| {
            eprintln!("{e}");
            1
        })?;
    let me = ok(p.self_pane(""))?;
    ok(p.require_agent_pane(&me))?;
    if o.list {
        return picker::list(p, &me);
    }
    let agent = !o.from.is_empty() && !o.popup;
    let mut picker = picker::Picker::default();
    let target = match o.target {
        "" if agent => return fail("pass what to connect to: codex, claude, a name or a pane id"),
        "" => match picker.pick(p, &me, o.all)? {
            Some(t) => t,
            None => return Ok(()),
        },
        t => t.to_owned(),
    };
    if target.is_empty() {
        return fail("nothing selected");
    }
    let peer = if agent {
        target::resolve(p, &me, &target)?
    } else {
        ok(p.resolve_pane(&target))?
    };
    ok(p.require_agent_pane(&peer))?;
    if peer == me {
        return fail("cannot connect a pane to itself");
    }
    form::name(p, &me, &peer, o.name, agent)?;
    ok(p.add_peer(&me, &peer))?;
    ok(p.add_peer(&peer, &me))?;
    ok(p.refresh_labels(true))?;
    let msg = format!("connected {} <-> {}", p.label(&me), p.label(&peer));
    println!("{msg}");
    if o.popup {
        tm(&["display-message", &msg])?;
    }
    notice(p, &me, &peer);
    Ok(())
}
fn notice(p: &P, me: &str, peer: &str) {
    let win = "#{session_name}:#{window_index}";
    let here = display(me, win);
    if here == display(peer, win) || !display(peer, "#{@parent}").is_empty() {
        return;
    }
    let cmd = pane_command(p.tmux, peer).unwrap_or_default();
    if !cmd.contains("claude") && !cmd.contains("codex") {
        return;
    }
    let name = p.pane_name(me);
    let dest = p.pane_name(peer);
    let cmd = pane_command(p.tmux, me).unwrap_or_default();
    let project = target::pane_project(p.tmux, me);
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
