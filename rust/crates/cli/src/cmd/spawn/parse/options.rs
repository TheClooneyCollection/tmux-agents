//! The `tmux-spawn` option values clap read, and the first problem in them.

use super::{cli, ordered, Args, End, Exit};
use clap::ArgMatches;
use std::ffi::OsString;

/// Options that take a value, with the error for a missing or empty one;
/// an empty error accepts an empty value and exits 1 on a missing one.
const VALUED: [(&str, &str); 11] = [
    ("name", "--name needs a name"),
    ("role", "--role needs a role"),
    ("mission", "--mission needs an ID"),
    ("message-file", "--message-file needs a path"),
    ("from", ""),
    ("resume", "--resume needs a name"),
    ("resume-id", "--resume-id needs an id"),
    ("parent", ""),
    ("for", ""),
    ("split", "--split needs an agent name or pane id"),
    ("size", "--size needs a percentage (1% to 99%)"),
];

/// The first option problem, by where bash met it. Values come before
/// the word that ends the options, so any problem in them comes first.
pub(super) fn first_exit(m: &ArgMatches, end: &End, rest: &[OsString]) -> Option<Exit> {
    let mut exits: Vec<(usize, &str)> = Vec::new();
    for (id, need) in VALUED {
        for (n, (at, value)) in ordered::values(m, id).into_iter().enumerate() {
            if value.is_empty() && !need.is_empty() {
                exits.push((at, need));
            } else if id == "message-file" && n > 0 {
                exits.push((at, "--message-file may be specified only once"));
            }
        }
    }
    if m.get_count("right") + m.get_count("below") > 1 {
        let at = ["right", "below"].map(|id| ordered::last_at(m, id).unwrap_or(0));
        exits.push((at[0].max(at[1]), "choose only one of --right and --below"));
    }
    if let Some((_, text)) = exits.into_iter().min_by_key(|(at, _)| *at) {
        return Some(Exit::Die(text.into()));
    }
    Some(match end {
        End::Missing(at) => {
            let id = rest[*at].to_string_lossy();
            match VALUED.iter().find(|(k, _)| id.get(2..) == Some(k)) {
                Some((_, need)) if !need.is_empty() => Exit::Die((*need).into()),
                _ => Exit::Status(1),
            }
        }
        End::Bad(at, explain) => {
            if *explain {
                ordered::explain(cli::spawn(), &rest[*at]);
            }
            Exit::Usage
        }
        End::Help(_) => Exit::Help,
        End::Version(_, line) => Exit::Version(line.clone()),
        _ => return None,
    })
}

/// The option values and switches into `a`.
pub(super) fn fill(a: &mut Args, m: &ArgMatches) {
    let value = |id| ordered::value(m, id).cloned().unwrap_or_default();
    (a.name, a.role, a.mission) = (value("name"), value("role"), value("mission"));
    (a.message_file, a.from) = (value("message-file"), value("from"));
    (a.resume, a.resume_id, a.parent) = (value("resume"), value("resume-id"), value("parent"));
    (a.for_name, a.split_target) = (value("for"), value("split"));
    if let Some(size) = ordered::value(m, "size") {
        a.split_size = size.clone();
        a.split_options = true;
    }
    (a.plain, a.open, a.exact) = (m.get_flag("plain"), m.get_flag("open"), m.get_flag("exact"));
    (a.member, a.here) = (m.get_flag("member"), m.get_flag("here"));
    a.list_closed = m.get_flag("list-closed");
    a.name_given = ordered::value(m, "name").is_some();
    if let Some(agent) = ordered::value(m, "AGENT") {
        a.role_agent_token = true;
        a.agent = agent.clone();
    }
    for id in ["right", "below"] {
        if m.get_count(id) > 0 {
            a.split_direction = format!("--{id}").into();
            a.split_options = true;
        }
    }
}
