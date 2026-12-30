use super::*;
use crate::adapters::Plain;
use std::os::unix::process::CommandExt;
use ta_store::identity;

pub(super) fn valid(id: &str) -> Result<()> {
    if ta_core::ids::valid_agent_id(id) {
        Ok(())
    } else {
        Err(Error::Die(format!("invalid agent id: {id}")))
    }
}

pub(super) fn dismiss(target: &str) -> Result<()> {
    crate::cmd::agents::chip::require_tmux()?;
    if let Some(id) = target.strip_prefix("closed:") {
        valid(id)?;
        let dir = crate::adapters::sessions_dir();
        for file in [dir.join(id), dir.join(format!(".record-{id}.lock"))] {
            if let Err(e) = fs::remove_file(&file) {
                if e.kind() != io::ErrorKind::NotFound {
                    eprintln!("rm: {}: {e}", file.display());
                    return Err(Error::Fail);
                }
            }
        }
        return Ok(());
    }
    let id = if let Some(id) = target.strip_prefix("command:") {
        id.into()
    } else {
        let id = tm(&["show-options", "-pqv", "-t", target, "@shell_command_id"])?;
        if id.is_empty() {
            return check(Command::new(format!("{}/tmux-dismiss", here())).arg(name(target)?));
        }
        id
    };
    check(Command::new(format!("{}/tmux-shell", here())).args(["--clear-command", &id]))
}

fn name(pane: &str) -> Result<String> {
    tm(&["display-message", "-p", "-t", pane, "#{@agent}"])
}

fn reopen(args: &[&str]) -> Result<()> {
    crate::trace::record("agents", true);
    let _ = Command::new(format!("{}/tmux-agents", here()))
        .args(args)
        .exec();
    Err(Error::Fail)
}

pub(super) fn attach(args: &[&str]) -> Result<()> {
    let arg = |i: usize, d| args.get(i).copied().filter(|v| !v.is_empty()).unwrap_or(d);
    let p = arg(0, "");
    let win = tm(&["display-message", "-p", "-t", p, "#{window_id}"])?;
    let selected = name(p)?;
    let session = tm(&["display-message", "-p", "-t", p, "#{session_name}"])?;
    let socket = var("TMUX");
    check(Command::new("tmux").env_remove("TMUX").args([
        "-S",
        socket.split(',').next().unwrap_or(""),
        "attach-session",
        "-t",
        &format!("={session}"),
        ";",
        "select-window",
        "-t",
        &win,
    ]))?;
    reopen(&[
        "--client",
        arg(1, ""),
        "--select",
        &selected,
        "--scope",
        arg(2, "window"),
        "--mode",
        arg(3, "sub"),
    ])
}

fn resume(id: &str, client: &str) -> Result<String> {
    use std::io::Read;
    let (mut reader, writer) = io::pipe().map_err(|_| Error::Fail)?;
    let mut child = Command::new(format!("{}/tmux-spawn", here()))
        .args(["--resume-id", id])
        .stdout(writer.try_clone().map_err(|_| Error::Fail)?)
        .stderr(writer)
        .spawn()
        .map_err(|_| Error::Fail)?;
    let mut output = Vec::new();
    let read = reader.read_to_end(&mut output);
    let status = child.wait().map_err(|_| Error::Fail)?;
    read.map_err(|_| Error::Fail)?;
    if !status.success() {
        tm(&[
            "display-message",
            "-c",
            client,
            "-d",
            "6000",
            String::from_utf8_lossy(&output).trim_end_matches('\n'),
        ])?;
        return Err(Error::Fail);
    }
    // An invalid ID or a failed listing leaves no pane, which accept refuses.
    let pane = identity::find_pane_by_id(&mut Plain, id);
    Ok(String::from_utf8_lossy(&pane).into_owned())
}

/// `is_agents_session SESSION`.
fn is_agents_session(session: &str) -> bool {
    let prefix = options::get(
        &mut options::settings(None),
        "TMUX_AGENTS_PREFIX",
        "@tmux_agents_session_prefix",
        "agents",
    );
    let prefix = prefix.to_string_lossy();
    session
        .strip_prefix(&*prefix)
        .is_some_and(|rest| rest.starts_with('-'))
}

pub(super) fn accept(client: &str, key: &str, target: &str, view: View) -> Result<()> {
    if target.starts_with("command:") {
        preview::command(target)?;
        use std::io::IsTerminal;
        if io::stdin().is_terminal() {
            eprint!("Press Enter to return")
        }
        let _ = io::stdin().read_line(&mut String::new());
        return reopen(&["--client", client]);
    }
    let pane = match target.strip_prefix("closed:") {
        Some(id) => resume(id, client)?,
        None => target.into(),
    };
    if pane.is_empty() {
        return Err(Error::Fail);
    }
    let label = name(&pane)?;
    let session = tm(&["display-message", "-p", "-t", &pane, "#{session_name}"])?;
    if key != "ctrl-o" && is_agents_session(&session) {
        let popup = format!(
            "sleep 0.2; tmux display-popup -c '{client}' -E -w 90% -h 90% \
             -T ' {label}  (prefix + d: back to the list) ' \
             '{}/tmux-agents --view {pane} {client} {} {}'",
            here(),
            view.scope(),
            view.mode()
        );
        tm(&["run-shell", "-b", &popup])?;
    } else {
        tm(&["switch-client", "-c", client, "-t", &pane])?;
        tm(&[
            "display-message",
            "-c",
            client,
            "-d",
            "4000",
            &format!("jumped to {label} · prefix + L to go back"),
        ])?;
    }
    Ok(())
}
