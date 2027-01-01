//! Which closed record to reopen: `closed_record`, `closed_row`, the name
//! lookup that refuses ambiguity and `--list-closed`, over [`Closed`].
//! Closed records are selected by identity, never by a live namesake.
mod live;
#[cfg(test)]
mod tests;

use super::super::create::{lossy, Fail};
use super::super::parse::Args;
pub use live::{pane_by_id, Live};
use ta_core::ids::valid_agent_id;
use ta_tmux::ports::Closed;

/// `record_get ID KEY`; status 1 when unreadable.
fn record(c: &dyn Closed, id: &str, key: &str) -> Result<String, Fail> {
    c.record(id, key).ok_or(1)
}

fn die<T>(c: &mut dyn Closed, text: &str) -> Result<T, Fail> {
    c.err(&format!("tmux-spawn: {text}\n"));
    Err(1)
}

/// `closed_record ID`: a non-launcher record with no live pane.
fn closed_record(c: &dyn Closed, id: &str) -> bool {
    if c.record(id, "launcher").unwrap_or_default() == "1" {
        return false;
    }
    c.has_record(id) && c.pane_by_id(id).is_empty()
}

/// `agent_name_by_id ID`: the live label, else the recorded name.
fn name_by_id(c: &dyn Closed, id: &str) -> Result<String, Fail> {
    if !valid_agent_id(id) {
        return Err(1);
    }
    match c.pane_by_id(id) {
        pane if pane.is_empty() => record(c, id, "name"),
        pane => Ok(c.name(&pane)),
    }
}

/// `closed_row ID`: id, name, closed time, parent label and project.
fn closed_row(c: &dyn Closed, id: &str) -> Result<String, Fail> {
    let parent_id = record(c, id, "parent")?;
    let mut parent = record(c, id, "parent_name")?;
    if !parent_id.is_empty() {
        let current = name_by_id(c, &parent_id)?;
        if !current.is_empty() {
            parent = current;
        }
    }
    let field = |key| record(c, id, key);
    Ok(format!(
        "{id}\t{}\t{}\t{parent}\t{}\n",
        field("name")?,
        field("closed")?,
        field("dir")?
    ))
}

/// The one closed record `--resume NAME` names, or the refusal.
fn by_name(c: &mut dyn Closed, name: &str) -> Result<String, Fail> {
    let mut matches = c.ids_by_name(name);
    matches.retain(|id| closed_record(c, id));
    match matches.len() {
        0 => die(
            c,
            &format!("no closed record of a sub agent named '{name}'"),
        ),
        1 => Ok(matches.remove(0)),
        _ => {
            c.err(&format!(
                "Several closed agents are named '{name}'; choose --resume-id:\n"
            ));
            for id in &matches {
                let row = closed_row(c, id)?;
                c.err(&row);
            }
            Err(1)
        }
    }
}

/// The record to reopen: `--resume-id`, or the one closed `--resume NAME`.
pub fn closed(c: &mut dyn Closed, a: &Args) -> Result<String, Fail> {
    let id = match a.resume.is_empty() {
        true => lossy(&a.resume_id).into_owned(),
        false => by_name(c, &lossy(&a.resume))?,
    };
    if !valid_agent_id(&id) {
        return die(c, &format!("invalid agent id '{id}'"));
    }
    if !closed_record(c, &id) {
        return die(c, &format!("'{id}' has no closed record or is still open"));
    }
    Ok(id)
}

/// `--list-closed`: the header, then every resumable closed record's row in
/// glob order. Rows print as they are read, as the script's loop does.
pub fn list(c: &mut dyn Closed) -> Result<(), Fail> {
    c.print("id\tname\tclosed\tparent\tproject\n");
    for id in c.ids() {
        if !valid_agent_id(&id) || !closed_record(c, &id) {
            continue;
        }
        if c.record(&id, "id").unwrap_or_default().is_empty() {
            continue;
        }
        let row = closed_row(c, &id)?;
        c.print(&row);
    }
    Ok(())
}
