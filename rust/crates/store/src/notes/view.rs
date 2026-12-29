//! Read-only views of a note selection: listing, hook summary, snapshot, digest.
use super::{clock, perl_num, Note};
use std::collections::BTreeMap;
use ta_core::json::{self, Style, Value};

pub fn first_line(text: &str) -> String {
    let line = text.split(['\r', '\n']).next().unwrap_or_default();
    if line.chars().count() > 80 {
        format!("{}...", line.chars().take(80).collect::<String>())
    } else {
        line.into()
    }
}

pub struct Sender {
    pub name: String,
    pub count: usize,
    pub latest: String,
    pub latest_at: f64,
}

fn groups(notes: &[Note]) -> BTreeMap<&str, Vec<&Note>> {
    let mut groups: BTreeMap<&str, Vec<&Note>> = BTreeMap::new();
    for note in notes {
        groups.entry(&note.from_name).or_default().push(note);
    }
    groups
}

pub fn senders(notes: &[Note]) -> Vec<Sender> {
    let summary = |(name, group): (&str, Vec<&Note>)| {
        let last = group[group.len() - 1];
        Sender {
            name: name.into(),
            count: group.len(),
            latest: first_line(&last.text),
            latest_at: last.at,
        }
    };
    groups(notes).into_iter().map(summary).collect()
}

/// `notes_snapshot`: one JSON line describing the selection.
pub fn snapshot(notes: &[Note]) -> String {
    let num = |v: f64| Value::Number(perl_num(v));
    let text = |s: &str| Value::String(s.into());
    let count = |n: usize| Value::Number(n.to_string());
    let sender = |s: Sender| {
        let fields = [
            ("name", text(&s.name)),
            ("count", count(s.count)),
            ("latest", text(&s.latest)),
            ("latest_at", num(s.latest_at)),
        ];
        Value::Object(fields.into_iter().map(|(k, v)| (k.into(), v)).collect())
    };
    let latest = notes.last();
    let fields = [
        ("count", count(notes.len())),
        (
            "senders",
            Value::Array(senders(notes).into_iter().map(sender).collect()),
        ),
        ("latest_id", num(latest.map_or(0.0, |n| n.id))),
        ("latest", text(&first_line(latest.map_or("", |n| &n.text)))),
        ("latest_at", num(latest.map_or(0.0, |n| n.at))),
        ("latest_from", text(latest.map_or("", |n| &n.from_name))),
    ];
    let object = Value::Object(fields.into_iter().map(|(k, v)| (k.into(), v)).collect());
    json::dumps(&object, Style::Compact) + "\n"
}

/// `notes_summary`: the one-line hook summary, empty with no notes.
pub fn summary(notes: &[Note], name: &str) -> String {
    if notes.is_empty() {
        return String::new();
    }
    let line = |s: Sender| {
        format!(
            "{} ({}), latest {}: {}",
            s.name,
            s.count,
            clock(s.latest_at),
            s.latest
        )
    };
    let parts: Vec<String> = senders(notes).into_iter().map(line).collect();
    format!(
        "agent notes: {} unread; {}. Read with: tmux-notes --from {name}\n",
        notes.len(),
        parts.join("; ")
    )
}

/// The idle digest's prompt text for one observed snapshot.
pub fn digest(notes: &[Note], since: f64, name: &str, continuing: bool) -> String {
    let line = |s: Sender| format!("{} ({}): {}", s.name, s.count, s.latest);
    let parts: Vec<String> = senders(notes).into_iter().map(line).collect();
    let prefix = if continuing {
        "Continuing from last update ... "
    } else {
        ""
    };
    let read = format!("Read with: tmux-notes --from {name} --all --keep-unread");
    format!(
        "{prefix}{} agent notes since {}: {}. {read}",
        notes.len(),
        clock(since),
        parts.join("; ")
    )
}

/// The full read listing, grouped by sender and ordered by time then ID.
pub fn listing(notes: &[Note]) -> String {
    let mut out = String::new();
    for (sender, mut group) in groups(notes) {
        out.push_str(&format!("{sender}:\n"));
        group.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.id.total_cmp(&b.id)));
        for n in group {
            let id = perl_num(n.id);
            out.push_str(&format!(
                "  {} {id} [{}] {}\n",
                clock(n.at),
                n.message_id,
                n.text
            ));
        }
    }
    out
}
