//! Which closed record to reopen: `closed_record`, `closed_row`, the name
//! lookup that refuses ambiguity and `--list-closed`. Closed records are
//! selected by identity, never by a live namesake.

use super::super::create::caller::record;
use super::super::create::{die, lossy, Fail};
use super::super::parse::Args;
use ta_core::ids::valid_agent_id;
use ta_store::identity::record_ids_by_name;
use ta_store::paths::Paths;
use ta_tmux::cmd::Tmux;

/// `find_pane_by_id ID`: the first live pane holding `id`, else empty.
pub fn pane_by_id(tmux: &Tmux, id: &str) -> String {
    if !valid_agent_id(id) {
        return String::new();
    }
    let out = tmux.run(&["list-panes", "-a", "-F", "#{pane_id} #{@agent_id}"]);
    let out = out.map(|o| o.stdout).unwrap_or_default();
    let text = String::from_utf8_lossy(&out);
    for line in text.lines() {
        let mut words = line.split_ascii_whitespace();
        if let (Some(pane), Some(aid)) = (words.next(), words.next()) {
            if aid == id {
                return pane.to_owned();
            }
        }
    }
    String::new()
}

/// `closed_record ID`: a non-launcher record with no live pane.
fn closed_record(tmux: &Tmux, id: &str) -> bool {
    if record(id, "launcher").unwrap_or_default() == "1" {
        return false;
    }
    let file = Paths::from_env().sessions_dir().join(id);
    file.is_file() && pane_by_id(tmux, id).is_empty()
}

/// `agent_name_by_id ID`: the live label, else the recorded name.
fn name_by_id(tmux: &Tmux, id: &str) -> Result<String, Fail> {
    if !valid_agent_id(id) {
        return Err(1);
    }
    match pane_by_id(tmux, id) {
        pane if pane.is_empty() => record(id, "name"),
        pane => {
            let out = tmux.run(&["display-message", "-p", "-t", &pane, "#{@agent}"]);
            let out = out.map(|o| o.stdout).unwrap_or_default();
            Ok(String::from_utf8_lossy(&out)
                .trim_end_matches('\n')
                .to_owned())
        }
    }
}

/// `closed_row ID`: id, name, closed time, parent label and project.
fn closed_row(tmux: &Tmux, id: &str) -> Result<String, Fail> {
    let parent_id = record(id, "parent")?;
    let mut parent = record(id, "parent_name")?;
    if !parent_id.is_empty() {
        let current = name_by_id(tmux, &parent_id)?;
        if !current.is_empty() {
            parent = current;
        }
    }
    let field = |key| record(id, key);
    Ok(format!(
        "{id}\t{}\t{}\t{parent}\t{}\n",
        field("name")?,
        field("closed")?,
        field("dir")?
    ))
}

/// The one closed record `--resume NAME` names, or the refusal.
fn by_name(tmux: &Tmux, name: &str) -> Result<String, Fail> {
    let dir = Paths::from_env().sessions_dir();
    let mut matches = record_ids_by_name(&dir, name.as_bytes());
    matches.retain(|id| closed_record(tmux, id));
    match matches.len() {
        0 => die(format!("no closed record of a sub agent named '{name}'")),
        1 => Ok(matches.remove(0)),
        _ => {
            eprintln!("Several closed agents are named '{name}'; choose --resume-id:");
            for id in &matches {
                eprint!("{}", closed_row(tmux, id)?);
            }
            Err(1)
        }
    }
}

/// The record to reopen: `--resume-id`, or the one closed `--resume NAME`.
pub fn closed(tmux: &Tmux, a: &Args) -> Result<String, Fail> {
    let id = match a.resume.is_empty() {
        true => lossy(&a.resume_id).into_owned(),
        false => by_name(tmux, &lossy(&a.resume))?,
    };
    if !valid_agent_id(&id) {
        return die(format!("invalid agent id '{id}'"));
    }
    if !closed_record(tmux, &id) {
        return die(format!("'{id}' has no closed record or is still open"));
    }
    Ok(id)
}

/// `--list-closed`: the header, then every resumable closed record's row in
/// glob order. Rows print as they are read, as the script's loop does.
pub fn list(tmux: &Tmux) -> Result<(), Fail> {
    println!("id\tname\tclosed\tparent\tproject");
    let dir = Paths::from_env().sessions_dir();
    let entries = std::fs::read_dir(&dir).into_iter().flatten().flatten();
    let mut ids: Vec<String> = entries
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    ids.sort();
    for id in ids {
        if !valid_agent_id(&id) || !closed_record(tmux, &id) {
            continue;
        }
        if record(&id, "id").unwrap_or_default().is_empty() {
            continue;
        }
        print!("{}", closed_row(tmux, &id)?);
    }
    Ok(())
}
