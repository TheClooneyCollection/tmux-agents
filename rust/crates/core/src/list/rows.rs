//! Picker rows from the typed list snapshot.
use super::graph::{Closed, Command, Snapshot, View};
use super::pane::{secs, Pane};
use super::timefmt::cell;
use super::width::waiting_report;
use std::collections::HashMap;

type Bytes<'a> = &'a [u8];
/// Pinned rows sort before every section rank; closed ones after.
const OFFSET: i64 = 20_000_000_000;

pub struct Row<'a> {
    pub rank: i64,
    pub section: Vec<u8>,
    pub id: Vec<u8>,
    pub label: Bytes<'a>,
    pub status: Bytes<'a>,
    pub owner: Bytes<'a>,
    pub report: Vec<u8>,
    pub timing: String,
    pub member: bool,
    pub project: Bytes<'a>,
    pub parent_project: Bytes<'a>,
}

fn status<'a>(p: &Pane<'a>) -> (i64, Bytes<'a>) {
    if p.command.is_some() {
        return (3, p.command_status);
    }
    let (rank, text) = match () {
        _ if p.dead => (5, "✗ exited"),
        _ if p.perm.is_some() => (0, "⚠ permission"),
        _ if p.message.is_some() => (1, "✉ message waiting"),
        _ if p.shell => (3, "shell"),
        _ if !p.tracked => (3, "-"),
        _ if p.state == b"needs_you" => (1, "◆ needs you"),
        _ if p.state == b"idle" => (3, "○ idle"),
        _ if p.state == b"done" => (4, "✓ done"),
        _ => (2, "⠿ working"),
    };
    (rank, text.as_bytes())
}

/// When the pane started waiting on the user: permission, else a message.
fn attention<'a>(p: &Pane<'a>) -> Option<Bytes<'a>> {
    p.perm.or(p.message)
}

fn timing(p: &Pane, now: i64) -> String {
    let wait = attention(p);
    if !p.tracked {
        return cell(now, wait.and_then(secs), None);
    }
    let since = wait.unwrap_or(
        if p.state == b"needs_you" && secs(p.state_since).is_none() {
            p.attention
        } else {
            p.state_since
        },
    );
    let mut work = secs(p.worked);
    if let (Some(worked), Some(start)) = (work, secs(p.turn_start)) {
        if p.state == b"working" && wait.is_none() && !p.dead {
            work = Some(worked + (now - start).max(0));
        }
    }
    cell(now, secs(since), work)
}

/// Agent ids of direct registrations: `a` and lowercase hex.
fn direct(key: &[u8]) -> bool {
    let hex = |b: &u8| b.is_ascii_digit() || (b'a'..=b'f').contains(b);
    key.len() > 1 && key[0] == b'a' && key[1..].iter().all(hex)
}

/// Whether the pane is listed, and if so whether it is pinned to the top.
fn visible(p: &Pane, v: &View, prefixed: bool, all: bool, windows: bool) -> Option<bool> {
    let direct = direct(p.key);
    let child = p.parent != b"-";
    let global = p.tracked && (p.state == b"needs_you" || (p.startup_wait && p.perm.is_some()));
    let live = !p.dead;
    let named = p.name.is_some() && (all || child || p.shell || (live && global));
    if !direct && !named && p.message.is_none() {
        return None;
    }
    if live && (p.message.is_some() || (child && p.perm.is_some()) || global) {
        return Some(true);
    }
    if !all && p.member && !prefixed || !direct && !windows && !v.local {
        return None;
    }
    Some(false)
}

fn report(p: &Pane, waiting: &[u8], status: &[u8]) -> Vec<u8> {
    let text = if p.command.is_some() {
        p.command_text
    } else {
        p.activity
    };
    if status == "✓ done".as_bytes() && !matches!(text, b"" | b"-") {
        return waiting_report(p.state, waiting, &["done · ".as_bytes(), text].concat());
    }
    waiting_report(p.state, waiting, text)
}

struct Lister<'a, 'p> {
    s: &'a Snapshot<'a>,
    panes: HashMap<Bytes<'a>, &'a Pane<'a>>,
    prefix: &'p [u8],
    now: i64,
}

impl<'a> Lister<'a, '_> {
    fn project_of(&self, p: &Pane<'a>) -> Bytes<'a> {
        match p.session.strip_prefix(self.prefix) {
            Some(project) => project,
            None => self.s.project(p.path),
        }
    }

    fn project(&self, path: &[u8]) -> Bytes<'a> {
        self.s.project(path)
    }

    fn live(&self, p: &Pane<'a>, all: bool, windows: bool) -> Option<Row<'a>> {
        let empty = View::default();
        let v = self.s.views.get(p.key).unwrap_or(&empty);
        let pinned = visible(p, v, p.session.starts_with(self.prefix), all, windows)?;
        let parent = self.panes.get(p.parent);
        let project = self.project_of(p);
        let (rank, status) = status(p);
        let mut row = Row {
            rank,
            section: project.to_vec(),
            id: p.key.to_vec(),
            label: p.label(),
            status,
            owner: parent.map_or(b"-", |r| r.name.unwrap_or(b"-")),
            report: report(p, &v.waits, status),
            timing: timing(p, self.now),
            member: p.member,
            project,
            parent_project: parent.map_or(b"", |r| self.project_of(r)),
        };
        if pinned {
            let since = attention(p).unwrap_or(p.attention);
            row.rank = secs(since).unwrap_or(self.now) - OFFSET;
            row.section = b"needs you".to_vec();
            let location = self
                .panes
                .get(v.visible)
                .map_or(b"".as_slice(), |r| r.location);
            let sep = " · ".as_bytes();
            let report = match row.report.as_slice() {
                b"-" => b"no report yet".as_slice(),
                text => text,
            };
            row.report = [location, sep, project, sep, report].concat();
        }
        Some(row)
    }

    fn closed(&self, r: &Closed<'a>) -> Row<'a> {
        let project = self.project(r.dir);
        let count = self.s.closed.len();
        Row {
            rank: OFFSET - secs(r.closed).unwrap_or(0),
            section: format!("closed ({count}) · enter reopens").into_bytes(),
            id: [b"closed:".as_slice(), r.id].concat(),
            label: r.name,
            status: "↺ closed".as_bytes(),
            owner: r.owner,
            report: project.to_vec(),
            timing: cell(self.now, secs(r.closed), secs(r.worked)),
            member: r.member,
            project,
            parent_project: b"",
        }
    }

    fn command(&self, r: &Command<'a>) -> Row<'a> {
        Row {
            rank: 6,
            section: b"commands".to_vec(),
            id: [b"command:".as_slice(), r.id].concat(),
            label: r.name,
            status: r.status,
            owner: r.owner,
            report: r.command.to_vec(),
            timing: cell(self.now, secs(r.created), None),
            member: false,
            project: self.project(r.dir),
            parent_project: b"",
        }
    }
}

/// The picker rows of `s`, by section (its best rank first), then rank.
/// Closed sessions follow their ids, saved commands their creation time.
pub fn rows<'a>(
    s: &'a Snapshot<'a>,
    prefix: &[u8],
    now: i64,
    all: bool,
    windows: bool,
) -> Vec<Row<'a>> {
    let mut panes = HashMap::new();
    for p in &s.panes {
        panes.entry(p.key).or_insert(p);
    }
    let list = Lister {
        s,
        panes,
        prefix,
        now,
    };
    let mut rows: Vec<_> = s
        .panes
        .iter()
        .filter_map(|p| list.live(p, all, windows))
        .collect();
    let mut closed: Vec<_> = s.closed.iter().collect();
    closed.sort_by_key(|r| r.id);
    closed.dedup_by_key(|r| r.id);
    rows.extend(closed.into_iter().map(|r| list.closed(r)));
    let mut commands: Vec<_> = s.commands.iter().collect();
    commands.sort_by_key(|r| (secs(r.created), r.id));
    commands.dedup_by_key(|r| r.id);
    rows.extend(commands.into_iter().map(|r| list.command(r)));
    let mut best = HashMap::new();
    for r in &rows {
        let rank = best.entry(r.section.clone()).or_insert(r.rank);
        *rank = (*rank).min(r.rank);
    }
    rows.sort_by(|a, b| {
        (best[&a.section], &a.section, a.rank).cmp(&(best[&b.section], &b.section, b.rank))
    });
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command<'a>(id: &'a str, created: &'a str) -> Command<'a> {
        Command {
            id: id.as_bytes(),
            created: created.as_bytes(),
            dir: b"",
            name: b"n",
            owner: b"-",
            command: b"make",
            status: b"done",
        }
    }

    #[test]
    fn commands_follow_creation_then_id() {
        let mut s = Snapshot::default();
        s.commands = vec![command("b", "20"), command("c", "10"), command("a", "20")];
        let ids: Vec<_> = rows(&s, b"agents-", 100, false, false)
            .into_iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(ids, [b"command:c", b"command:a", b"command:b"]);
    }

    #[test]
    fn pinned_panes_lead_with_their_location() {
        let row: Vec<String> = "P %1 kid 0 100 working %0 work - /p work:1 - - @1 a1 90 30"
            .split(' ')
            .map(String::from)
            .chain((16..29).map(|i| if i == 22 { "1".into() } else { String::new() }))
            .collect();
        let rows_in = [row];
        let mut s = Snapshot::default();
        s.panes = rows_in.iter().filter_map(|r| Pane::parse(r)).collect();
        let out = rows(&s, b"agents-", 160, false, false);
        let [kid] = out.as_slice() else { panic!() };
        assert_eq!(kid.section, b"needs you");
        assert_eq!(kid.status, "⚠ permission".as_bytes());
        assert_eq!(kid.rank, 100 - OFFSET);
        assert_eq!(kid.timing, "1m");
        assert_eq!(kid.report, " ·  · no report yet".as_bytes());
    }
}
