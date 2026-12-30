//! The reopened pane: a hidden window or this shell pane, adopted, tagged
//! and recorded, then the waiting messages and, in place, the agent itself
//! as a child of this process.

use super::super::create::caller::{lift, record, P};
use super::super::create::shell::Shell;
use super::super::create::{env_text, status, Fail};
use super::super::parse::{quote_command, Args};
use super::reopen::Target;
use std::ffi::OsStr;
use std::io::{self, Write};
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use ta_tmux::cmd::Tmux;
use ta_tmux::spawn::{self as tm, show, Launch};

/// What the shell pane held before `--here`, restored when the agent exits.
struct Back {
    pane: String,
    shell: String,
    name: String,
    parent: String,
    member: String,
}

/// `tmux set-option -pu -t PANE KEY 2>/dev/null || true`.
fn unset(tmux: &Tmux, pane: &str, key: &str) {
    let mut cmd = tmux.command();
    let cmd = cmd.args(["set-option", "-pu", "-t", pane, key]);
    let _ = cmd.stdin(Stdio::null()).stderr(Stdio::null()).status();
}

fn bind(sh: &Shell, pane: &str, id: &str) -> Result<(), Fail> {
    let body = r#"ensure_agent_id "$1" "$2" >/dev/null"#;
    sh.call(body, &[pane.as_ref(), id.as_ref()]).map(|_| ())
}

/// `adopt PANE PARENT NAME [split]`: options, name, connection, labels.
fn adopt(
    tmux: &Tmux,
    sh: &Shell,
    p: &mut P,
    pane: &str,
    t: &Target,
    split: Option<bool>,
) -> Result<(), Fail> {
    let shell_exit = split.unwrap_or(false);
    tm::adopt_options(tmux, pane, split.is_some(), shell_exit, t.member)?;
    lift(p.set_name(pane, &t.name))?;
    if !t.parent.is_empty() {
        tm::set_pane(tmux, pane, "@parent", t.parent.as_ref())?;
        lift(p.add_peer(&t.parent, pane))?;
        lift(p.add_peer(pane, &t.parent))?;
    }
    lift(p.refresh_labels(true))?;
    status(Command::new(sh.bin().join("tmux-agents")).args(["--chip-layout", "on"]))
}

/// `--here`: take over this shell pane, remembering what it was.
fn here(tmux: &Tmux, sh: &Shell, p: &mut P, t: &Target, sub_exit: &str) -> Result<Back, Fail> {
    let pane = env_text("TMUX_PANE");
    let back = Back {
        shell: show(tmux, &pane, "@shell"),
        name: p.pane_name(&pane),
        parent: show(tmux, &pane, "@parent"),
        member: show(tmux, &pane, "@member"),
        pane,
    };
    unset(tmux, &back.pane, "@shell");
    unset(tmux, &back.pane, "@resume_shell");
    bind(sh, &back.pane, &t.id)?;
    adopt(tmux, sh, p, &back.pane, t, Some(sub_exit == "shell"))?;
    Ok(back)
}

fn depth(t: &Target) -> &str {
    if t.depth.is_empty() {
        "1"
    } else {
        &t.depth
    }
}

/// A hidden window in the project's agents session running the child.
fn hidden(tmux: &Tmux, sh: &Shell, p: &mut P, t: &Target) -> Result<String, Fail> {
    let here = sh.bin().join("tmux-spawn");
    let words: [&OsStr; 14] = [
        here.as_ref(),
        "--run".as_ref(),
        &t.kind,
        "".as_ref(),
        t.sid.as_ref(),
        "resume".as_ref(),
        t.id.as_ref(),
        "".as_ref(),
        "".as_ref(),
        "".as_ref(),
        "".as_ref(),
        "".as_ref(),
        "".as_ref(),
        t.args.as_ref(),
    ];
    let command = quote_command(&words);
    let session = sh.call(r#"agents_session_for "$1""#, &[t.dir.as_ref()])?;
    // An explicit agent passed the adapter check, so PATH is never forwarded.
    let launch = Launch {
        dir: t.dir.as_ref(),
        command: &command,
        sub_exit: "keep",
        depth: depth(t),
        codex_homes: &t.homes,
        path: None,
    };
    let env = tm::launch_env(&launch, |k: &str| std::env::var_os(k));
    let pane = tm::open_window(tmux, &session, &t.name, &launch, env).ok_or(1u8)?;
    bind(sh, &pane, &t.id)?;
    adopt(tmux, sh, p, &pane, t, None)?;
    Ok(pane)
}

/// The thread, role and mission tags the record keeps.
fn tag(tmux: &Tmux, pane: &str, t: &Target) -> Result<(), Fail> {
    if t.kind != "claude" {
        tm::set_pane(tmux, pane, "@codex_thread", t.sid.as_ref())?;
    }
    for (key, option) in [("role", "@role"), ("mission", "@mission")] {
        let saved = record(&t.id, key)?;
        if !saved.is_empty() {
            tm::set_pane(tmux, pane, option, saved.as_ref())?;
        }
    }
    Ok(())
}

const FINISH: &str = r#"pane="$1" id="$2" name="$3" parent="$4" here="$5"
agent_restore_work "$pane" "$id"
registry sync
record_set "$id" name "$name"
record_set "$id" closed ""
if [ -n "$parent" ]; then
  remove_word "$parent" @closed "$id"
  record_set "$id" parent "$(ensure_agent_id "$parent")"
  record_set "$id" parent_name "$(pane_name "$parent")"
elif [ "$here" = 1 ]; then
  record_set "$id" parent ""
  record_set "$id" parent_name ""
fi"#;

/// Work state, registry and record, the report line, then what waited.
fn finish(sh: &Shell, p: &P, pane: &str, t: &Target, in_place: bool) -> Result<(), Fail> {
    let flag = if in_place { "1" } else { "" };
    let args: [&OsStr; 5] = [
        pane.as_ref(),
        t.id.as_ref(),
        t.name.as_ref(),
        t.parent.as_ref(),
        flag.as_ref(),
    ];
    sh.call(FINISH, &args)?;
    let (name, gone) = (
        &t.name,
        "its parent is gone, so it is not connected to anyone",
    );
    match t.parent.is_empty() {
        true => println!("reopened {name} ({pane}) with its conversation; {gone}."),
        false => println!(
            "reopened {name} ({pane}) with its conversation, connected to {}; send it the next task with tmux-ask.",
            p.pane_name(&t.parent)
        ),
    }
    let mut ask = Command::new(sh.bin().join("tmux-ask"));
    status(ask.args(["--retry", "--to", name]))
}

/// The agent as a child, so the suspended pane shell gets control back
/// when it exits; the private arguments restore the shell pane's options.
fn child(sh: &Shell, t: &Target, b: &Back) -> Result<(), Fail> {
    let mut cmd = Command::new(sh.bin().join("tmux-spawn"));
    cmd.current_dir(&t.dir).env("PWD", &t.dir);
    cmd.env_remove("TMUX_AGENTS_RUST_SCRIPT");
    cmd.env("TMUX_SPAWN_SUB_EXIT", "shell")
        .env("TMUX_SPAWN_DEPTH", depth(t))
        .env("TMUX_SPAWN_CODEX_HOMES", &t.homes);
    cmd.arg("--run").arg(&t.kind);
    cmd.args(["", &t.sid, "resume", &t.id, "", "here"]);
    cmd.args([&b.shell, &b.name, &b.parent, &b.member, &t.args]);
    let _ = io::stdout().flush();
    let done = cmd.status().map_err(|_| 127u8)?;
    let code = done
        .code()
        .unwrap_or_else(|| 128 + done.signal().unwrap_or(0));
    match code {
        0 => Ok(()),
        code => Err(code as u8),
    }
}

/// Open the pane, finish the record, deliver what waited and, in place,
/// run the agent.
pub fn open(
    tmux: &Tmux,
    sh: &Shell,
    p: &mut P,
    a: &Args,
    t: &Target,
    sub_exit: &str,
) -> Result<(), Fail> {
    let back = match a.here {
        true => Some(here(tmux, sh, p, t, sub_exit)?),
        false => None,
    };
    let pane = match &back {
        Some(b) => b.pane.clone(),
        None => hidden(tmux, sh, p, t)?,
    };
    tag(tmux, &pane, t)?;
    finish(sh, p, &pane, t, a.here)?;
    match back {
        Some(b) => child(sh, t, &b),
        None => Ok(()),
    }
}
