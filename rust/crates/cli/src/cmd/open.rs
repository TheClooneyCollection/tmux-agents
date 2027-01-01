//! `tmux-agents open NAME`: show a live agent on the caller's newest
//! client, in a popup when it lives in a hidden session.
mod live;
#[cfg(test)]
mod tests;

use super::peers::Adapter;
use crate::units::Outcome;
use std::{ffi::OsString, process::Stdio};
use ta_tmux::{
    cmd::Tmux,
    panes::{Error, Result},
    ports::Opener,
};

const HOST: Adapter = Adapter("tmux-agents-open");
pub fn run(args: &[OsString]) -> Outcome {
    use super::arguments::{self, value};
    let m = match arguments::parse(arguments::open().bin_name("tmux-agents open"), args) {
        Ok(m) => m,
        Err(code) => return Some(code),
    };
    let from = value(&m, "from");
    let name = value(&m, "NAME");
    let t = Tmux::from_env_or_plain();
    let mut live = live::Live::new(&t, HOST, from);
    HOST.finish(open(&mut live, name, from))
}

pub(super) fn query(t: &Tmux, args: &[&str]) -> Result<String> {
    let out = t
        .command()
        .args(args)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|_| Error::Fail)?;
    if !out.status.success() {
        return Err(Error::Fail);
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .trim_end_matches('\n')
        .into())
}

fn open(o: &mut dyn Opener, name: &str, from: &str) -> Result<()> {
    if from.is_empty() {
        o.require_trusted()?
    }
    o.require()?;
    o.ensure_ids()?;
    let caller = o.identify()?;
    let pane = o.find(name);
    if pane.is_empty() {
        return Err(Error::Die(format!("no agent named '{name}'")));
    }
    for id in [&caller, &pane] {
        o.require_agent(id)?;
        if o.display(id, "#{pane_dead}")? != "0" {
            return Err(Error::Die(format!("agent pane {id} is not live")));
        }
    }
    let session = o.display(&caller, "#{session_id}")?;
    let client = newest(&o.clients()?, &session).to_owned();
    if client.is_empty() {
        let text = format!("no client showing the session of '{from}'");
        return Err(Error::Die(text));
    }
    let target = o.display(&pane, "#{session_name}")?;
    if target.starts_with(&format!("{}-", o.prefix())) {
        let line = popup(&o.viewer(), name, &pane, &client);
        o.tmux(&["run-shell", "-b", &line])?;
        o.out(&format!("opened {name} in a popup"));
        return Ok(());
    }
    o.tmux(&["switch-client", "-c", &client, "-t", &pane])?;
    let flash = format!("jumped to {name} · prefix + L to go back");
    o.tmux(&["display-message", "-c", &client, "-d", "4000", &flash])?;
    o.out(&format!("opened {name}"));
    Ok(())
}

/// The client showing `session` with the latest activity; the first wins
/// a tie.
fn newest<'a>(rows: &'a str, session: &str) -> &'a str {
    let mut latest = None;
    let mut client = "";
    for row in rows.lines() {
        let mut fields = row.split('\t');
        let name = fields.next().unwrap_or_default();
        if fields.next() != Some(session) {
            continue;
        }
        let activity = fields
            .next()
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or_default();
        if latest.is_none_or(|last| activity > last) {
            latest = Some(activity);
            client = name
        }
    }
    client
}

/// The `run-shell -b` line: `display-popup` running the viewer, quoted
/// for both shells it passes through.
fn popup(viewer: &[String], name: &str, pane: &str, client: &str) -> String {
    let quote =
        |s: &str| String::from_utf8_lossy(&ta_core::text::quoted(s.as_bytes())).into_owned();
    let words: Vec<_> = viewer.iter().map(|w| quote(w)).collect();
    let viewer = format!(
        "{} --view {} {} window sub",
        words.join(" "),
        quote(pane),
        quote(client)
    );
    let title = format!(" {name}  (prefix + d: back to the list) ");
    format!(
        "tmux display-popup -c {} -E -w 90% -h 90% -T {} {}",
        quote(client),
        quote(&title),
        quote(&viewer)
    )
}
