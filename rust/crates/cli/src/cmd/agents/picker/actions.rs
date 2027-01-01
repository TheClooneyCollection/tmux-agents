//! The picker's actions over [`Picker`]: dismiss, the full-screen view and
//! accepting a row (resume, popup or jump).
mod live;
#[cfg(test)]
mod tests;

use super::View;
use ta_tmux::{
    panes::{Error, Result},
    ports::Picker,
};

pub(super) fn valid(id: &str) -> Result<()> {
    if ta_core::ids::valid_agent_id(id) {
        Ok(())
    } else {
        Err(Error::Die(format!("invalid agent id: {id}")))
    }
}

fn name(p: &mut dyn Picker, pane: &str) -> Result<String> {
    p.tmux(&["display-message", "-p", "-t", pane, "#{@agent}"])
}

fn display(p: &mut dyn Picker, pane: &str, format: &str) -> Result<String> {
    p.tmux(&["display-message", "-p", "-t", pane, format])
}

/// ctrl-x: forget a closed record, clear a shell command, or dismiss the
/// agent's subtree.
pub(super) fn dismiss(p: &mut dyn Picker, target: &str) -> Result<()> {
    p.require()?;
    if let Some(id) = target.strip_prefix("closed:") {
        valid(id)?;
        return p.remove_record(id);
    }
    let id = match target.strip_prefix("command:") {
        Some(id) => id.to_owned(),
        None => {
            let id = p.tmux(&["show-options", "-pqv", "-t", target, "@shell_command_id"])?;
            if id.is_empty() {
                let name = name(p, target)?;
                return p.run("dismiss", &[&name]);
            }
            id
        }
    };
    p.run("shell", &["--clear-command", &id])
}

/// `--view PANE CLIENT SCOPE MODE`: attach to the pane's session full
/// screen, then reopen the picker on it.
pub(super) fn attach(p: &mut dyn Picker, args: &[&str]) -> Result<()> {
    let arg = |i: usize, d| args.get(i).copied().filter(|v| !v.is_empty()).unwrap_or(d);
    let pane = arg(0, "");
    let window = display(p, pane, "#{window_id}")?;
    let selected = name(p, pane)?;
    let session = display(p, pane, "#{session_name}")?;
    p.attach(&session, &window)?;
    let (client, scope, mode) = (arg(1, ""), arg(2, "window"), arg(3, "sub"));
    let words = [
        "--client", client, "--select", &selected, "--scope", scope, "--mode", mode,
    ];
    p.reopen(&words)
}

/// `is_agents_session SESSION`.
fn is_agents_session(p: &dyn Picker, session: &str) -> bool {
    let prefix = p.prefix();
    let rest = session.strip_prefix(&*prefix);
    rest.is_some_and(|rest| rest.starts_with('-'))
}

/// Reopen a closed row, showing why on the client when it fails.
fn resume(p: &mut dyn Picker, id: &str, client: &str) -> Result<String> {
    match p.resume(id) {
        Ok(pane) => Ok(pane),
        Err(output) => {
            let text = output.trim_end_matches('\n');
            p.tmux(&["display-message", "-c", client, "-d", "6000", text])?;
            Err(Error::Fail)
        }
    }
}

/// enter or ctrl-o on a row: hidden agents open in a popup over the
/// viewer, others are jumped to.
pub(super) fn accept(
    p: &mut dyn Picker,
    client: &str,
    key: &str,
    target: &str,
    view: View,
) -> Result<()> {
    if target.starts_with("command:") {
        p.show_command(target)?;
        return p.reopen(&["--client", client]);
    }
    let pane = match target.strip_prefix("closed:") {
        Some(id) => resume(p, id, client)?,
        None => target.into(),
    };
    if pane.is_empty() {
        return Err(Error::Fail);
    }
    let label = name(p, &pane)?;
    let session = display(p, &pane, "#{session_name}")?;
    if key != "ctrl-o" && is_agents_session(p, &session) {
        let (scope, mode) = (view.scope(), view.mode());
        let exe = crate::self_exe::shell_line(&p.viewer());
        let viewer = format!("{exe} --view {pane} {client} {scope} {mode}");
        let popup = format!(
            "sleep 0.2; tmux display-popup -c '{client}' -E -w 90% -h 90% \
             -T ' {label}  (prefix + d: back to the list) ' '{}'",
            viewer.replace('\'', "'\\''")
        );
        p.tmux(&["run-shell", "-b", &popup])?;
        return Ok(());
    }
    p.tmux(&["switch-client", "-c", client, "-t", &pane])?;
    let flash = format!("jumped to {label} · prefix + L to go back");
    p.tmux(&["display-message", "-c", client, "-d", "4000", &flash])?;
    Ok(())
}
