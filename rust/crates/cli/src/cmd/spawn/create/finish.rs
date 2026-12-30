//! After the child is released: the mission helper limit warning, telling
//! a `--for` owner, the summary line and `finish_spawn`.
//! `bin/tmux-spawn` lines 919 to 996.

use super::super::parse::{resolution_line, Args};
use super::caller::{panes, Caller};
use super::native;
use super::pane::Plan;
use super::profile::Choice;
use super::shell::Shell;
use super::{die, lossy, status, Fail};
use crate::cmd::peers::native::capture;
use std::ffi::OsString;
use std::io::{self, Write};
use std::process::{Command, Stdio};
use ta_tmux::cmd::Tmux;
use ta_tmux::spawn::show;

/// `read -r helpers limit < <(agents_module mission usage LOG) || true`,
/// printed as `${helpers:-0}` and `${limit:-5}`; `None` when the mission
/// directory is unknown.
fn usage(mission: &str) -> Option<String> {
    let dir = crate::cmd::mission::mission_directory(None).ok()?;
    let log = dir.join(format!("{mission}.log"));
    let argv: Vec<OsString> = vec!["usage".into(), log.into_os_string()];
    let out = capture(|| crate::trace::call("mission", || crate::cmd::mission::run(&argv)))
        .map_or_else(|_| Vec::new(), |(_, o)| o);
    let out = String::from_utf8_lossy(&out);
    let line = out.split('\n').next().unwrap_or_default();
    let line = line.trim_matches([' ', '\t']);
    let (helpers, limit) = line.split_once([' ', '\t']).unwrap_or((line, ""));
    let limit = limit.trim_matches([' ', '\t']);
    let or = |v: &str, d: &str| {
        if v.is_empty() {
            d.to_owned()
        } else {
            v.to_owned()
        }
    };
    Some(format!("{}\n{}\n", or(helpers, "0"), or(limit, "5")))
}

fn warn(text: &str) {
    eprintln!("tmux-spawn: warning: {text}");
}

/// Who main is for a quiet note: the caller's parent, else
/// `<project>-main`.
fn main_name(tmux: &Tmux, pane: &str, from: &str) -> String {
    let parent = show(tmux, pane, "@parent");
    let mut name = match parent.is_empty() {
        true => String::new(),
        false => panes(tmux, from).pane_name(&parent),
    };
    if name.is_empty() {
        let project = native::pane_project(tmux, pane);
        if let Some(project) = project.filter(|p| !p.is_empty()) {
            name = format!("{project}-main");
        }
    }
    name
}

/// Above the mission's helper limit: warn, log and quietly note main.
/// Advisory only, so nothing here fails the spawn.
pub fn helper_limit(tmux: &Tmux, sh: &Shell, a: &Args, c: &Caller, p: &Plan) {
    let mission = lossy(&a.mission);
    if mission.is_empty() || a.role == "interface" {
        return;
    }
    let Some(usage) = usage(&mission) else {
        return warn(&format!("could not locate helper usage for {mission}"));
    };
    let mut nums = usage.lines().map(|n| n.trim().parse::<i64>().ok());
    let (Some(Some(helpers)), Some(Some(limit))) = (nums.next(), nums.next()) else {
        return;
    };
    if helpers <= limit {
        return;
    }
    let warning = format!(
        "{mission}: helpers {helpers}/{limit} after spawning {}. \
         Ask main to send follow-ups via mission send so a sub-mission takes over.",
        p.name
    );
    warn(&warning);
    let mut log = Command::new(sh.bin().join("tmux-agents"));
    log.args([
        "mission", "log", "--from", &p.name, &mission, &warning, "--kind", "note",
    ]);
    if status(&mut log).is_err() {
        warn(&format!("could not log helper limit warning for {mission}"));
    }
    let main = main_name(tmux, &c.pane, &lossy(&a.from));
    if show(tmux, &c.pane, "@role") == "main" || main == c.me {
        return;
    }
    if main.is_empty() {
        return warn(&format!("could not resolve main for {mission}"));
    }
    let mut note = Command::new(sh.bin().join("tmux-ask"));
    note.env("TMUX_ASK_SKIP_AUTO_LOG", "1")
        .stdout(Stdio::null());
    note.args(["--from", &c.me, "--note", &main, &warning]);
    if status(&mut note).is_err() {
        warn(&format!("could not quietly notify {main}"));
    }
}

fn out(text: &[u8]) {
    let mut stdout = io::stdout();
    let _ = stdout.write_all(text).and_then(|_| stdout.flush());
}

/// `finish_spawn`: the resolution line, then `--open`.
fn finish(sh: &Shell, a: &Args, c: &Caller, ch: &Choice, p: &Plan) -> Result<(), Fail> {
    let mut line = resolution_line(&a.role, &ch.agent, &a.agent_args, &ch.source);
    line.push(b'\n');
    out(&line);
    if !a.open {
        return Ok(());
    }
    let mut open = Command::new(sh.bin().join("tmux-agents"));
    status(open.args(["open", &p.name, "--from", &c.me]))
}

/// `--for`: tell the owner, with the brief, then say what happened.
fn told(
    sh: &Shell,
    c: &Caller,
    ch: &Choice,
    p: &Plan,
    a: &Args,
    full: bool,
    place: &str,
) -> Result<(), Fail> {
    let (agent, name, owner) = (lossy(&ch.agent), &p.name, &c.owner_name);
    let label = if a.member { "member" } else { "sub agent" };
    let mut msg = format!(
        "I spawned {name} ({agent}) for you: it is your {label} now, connected to you \
         (not to me), and it has no task yet. Introduce yourself to it (who you are, your role, \
         how you'll work together), then send it its first task: tmux-ask --from {owner} {name}. \
         It replies to you; close it with tmux-dismiss --from {owner} {name} when you're done \
         with it. Spawn helpers with tmux-spawn --role <role>; never a bare agent name."
    )
    .into_bytes();
    if !full {
        msg.extend_from_slice(b" Wait until it is at its prompt before sending; no skill or initial task was supplied.");
    }
    if !c.brief.is_empty() {
        msg.extend_from_slice(b"\n\nMy brief for it:\n");
        msg.extend_from_slice(std::os::unix::ffi::OsStrExt::as_bytes(c.brief.as_os_str()));
    }
    msg.push(b'\n');
    if !send(sh, &c.pane, owner, &msg) {
        return die(format!(
            "spawned {name} ({}) for {owner}, but couldn't tell {owner}; tell it yourself",
            p.pane
        ));
    }
    let line = match full {
        true => format!(
            "spawned {agent} ({}) as {name} for {owner}, {place}. Told {owner} to introduce \
             itself and send the first task; {name} replies to {owner}, not to you. \
             View: tmux-agents or prefix + a.\n",
            p.pane
        ),
        false => format!(
            "spawned {agent} ({}) as {name} for {owner}, {place}; task was not sent to it. \
             Told {owner} to send it with tmux-ask once the agent is at its prompt. \
             View: tmux-agents or prefix + a.\n",
            p.pane
        ),
    };
    out(line.as_bytes());
    Ok(())
}

/// `printf '%s\n' "$msg" | tmux-ask --from SELF OWNER >/dev/null`.
fn send(sh: &Shell, from: &str, owner: &str, msg: &[u8]) -> bool {
    let mut ask = Command::new(sh.bin().join("tmux-ask"));
    ask.args(["--from", from, owner])
        .stdin(Stdio::piped())
        .stdout(Stdio::null());
    let Ok(mut child) = ask.spawn() else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(msg);
    }
    child.wait().is_ok_and(|s| s.success())
}

/// The summary for the caller, then `finish_spawn`.
pub fn report(
    sh: &Shell,
    a: &Args,
    c: &Caller,
    ch: &Choice,
    p: &Plan,
    full: bool,
) -> Result<(), Fail> {
    let place = match c.split.is_empty() {
        true => format!("hidden in session \"{}\"", p.session),
        false => format!("in a visible split of {}", c.split),
    };
    if !a.for_name.is_empty() {
        told(sh, c, ch, p, a, full, &place)?;
        return finish(sh, a, c, ch, p);
    }
    let (agent, name) = (lossy(&ch.agent), &p.name);
    let line = if full {
        format!(
            "spawned {agent} ({}) as {name}, {place}; it will reply via tmux-ask. \
             View: tmux-agents or prefix + a.\n",
            p.pane
        )
    } else if p.manual {
        format!(
            "spawned {agent} ({}) as {name}, {place}; task was not sent: send it with \
             tmux-ask --from {} {name} once the agent is at its prompt. \
             View: tmux-agents or prefix + a.\n",
            p.pane, c.me
        )
    } else {
        format!(
            "spawned {agent} ({}) as {name}, {place}; send its first task with tmux-ask \
             once it is at its prompt. View: tmux-agents or prefix + a.\n",
            p.pane
        )
    };
    out(line.as_bytes());
    finish(sh, a, c, ch, p)
}
