//! The board records parsed into panes, missions and history lines.

use super::bytes::cat;
use std::collections::{HashMap, HashSet};

pub(super) struct Pane<'a> {
    pub(super) id: &'a [u8],
    pub(super) name: &'a [u8],
    pub(super) dead: bool,
    pub(super) perm: &'a [u8],
    pub(super) state: &'a [u8],
    pub(super) parent: &'a [u8],
    pub(super) activity: &'a [u8],
    pub(super) waiting: &'a [u8],
    pub(super) tracked: bool,
    pub(super) shell: bool,
    pub(super) command_id: &'a [u8],
    pub(super) command_status: &'a [u8],
}

impl<'a> Pane<'a> {
    pub(super) fn live(&self) -> bool {
        self.name != b"-" && !self.name.is_empty() && !self.dead && !self.shell
    }

    /// The shared list rank and status text.
    pub(super) fn status(&self) -> (u8, &'a [u8]) {
        if !self.command_id.is_empty() && self.command_id != b"-" {
            (3, self.command_status)
        } else if self.dead {
            (5, "✗ exited".as_bytes())
        } else if self.perm != b"-" {
            (0, "⚠ permission".as_bytes())
        } else if self.waiting != b"-" {
            (1, "✉ message waiting".as_bytes())
        } else if self.shell {
            (3, b"shell")
        } else if !self.tracked {
            (3, b"-")
        } else if self.state == b"needs_you" {
            (1, "◆ needs you".as_bytes())
        } else if self.state == b"idle" {
            (3, "○ idle".as_bytes())
        } else if self.state == b"done" {
            (4, "✓ done".as_bytes())
        } else {
            (2, "⠿ working".as_bytes())
        }
    }
}

/// A decimal field as a number; anything else is 0.
pub(super) fn num(t: &[u8]) -> f64 {
    std::str::from_utf8(t)
        .ok()
        .and_then(|t| t.trim().parse().ok())
        .filter(|n: &f64| n.is_finite())
        .unwrap_or(0.0)
}

/// A flag field: set only when it is `1`.
fn one(t: &[u8]) -> bool {
    t == b"1"
}

/// The SGR parameters `color()` gives a status.
pub(super) fn status_style(status: &[u8]) -> &'static str {
    match std::str::from_utf8(status).unwrap_or_default() {
        "⚠ permission" => "1;97;41",
        "◆ needs you" | "✉ message waiting" => "1;30;48;5;214",
        "⠿ working" => "38;5;117",
        "○ idle" | "↺ closed" => "38;5;244",
        "✓ done" => "38;5;114",
        _ => "38;5;240",
    }
}

pub(super) struct Mission<'a> {
    pub(super) id: &'a [u8],
    pub(super) title: &'a [u8],
    pub(super) owner: &'a [u8],
    pub(super) status: &'a [u8],
    pub(super) update: &'a [u8],
    pub(super) latest: &'a [u8],
    pub(super) done: &'a [u8],
    pub(super) done_time: f64,
    pub(super) history_count: f64,
    pub(super) history_open: f64,
    pub(super) live: f64,
    pub(super) goal: &'a [u8],
    pub(super) filtered: f64,
}

pub(super) struct LogLine<'a> {
    pub(super) time: Option<&'a [u8]>,
    pub(super) kind: &'a [u8],
    pub(super) text: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Board<'a> {
    pub(super) panes: Vec<Pane<'a>>,
    pub(super) index: HashMap<&'a [u8], usize>,
    pub(super) project: Option<&'a [u8]>,
    pub(super) width: f64,
    pub(super) missing: Option<&'a [u8]>,
    pub(super) missions: Vec<Mission<'a>>,
    pub(super) placement: HashSet<Vec<u8>>,
    pub(super) helpers: HashMap<&'a [u8], (&'a [u8], &'a [u8])>,
    pub(super) keep: HashSet<Vec<u8>>,
    pub(super) root: HashMap<&'a [u8], &'a [u8]>,
    pub(super) logs: HashMap<&'a [u8], Vec<LogLine<'a>>>,
    pub(super) kind: HashMap<&'a [u8], &'a [u8]>,
    pub(super) model: HashMap<&'a [u8], &'a [u8]>,
    pub(super) project_of: HashMap<&'a [u8], &'a [u8]>,
    pub(super) role: HashMap<&'a [u8], &'a [u8]>,
}

/// Records split on newlines, with no empty record after a final one.
pub(super) fn records(input: &[u8]) -> Vec<&[u8]> {
    if input.is_empty() {
        return Vec::new();
    }
    let input = input.strip_suffix(b"\n").unwrap_or(input);
    input.split(|&b| b == b'\n').collect()
}

/// The rest of `record` after its `n`th tab.
pub(super) fn after_tabs(record: &[u8], n: usize) -> Option<&[u8]> {
    let mut at = 0;
    for _ in 0..n {
        at += record[at..].iter().position(|&b| b == b'\t')? + 1;
    }
    Some(&record[at..])
}

/// A two-part key.
pub(super) fn pair(a: &[u8], b: &[u8]) -> Vec<u8> {
    cat(&[a, b"\x1c", b])
}

pub(super) fn parse_pane<'a>(field: impl Fn(usize) -> &'a [u8]) -> Pane<'a> {
    Pane {
        id: field(2),
        name: field(3),
        dead: one(field(4)),
        perm: field(5),
        state: field(6),
        parent: field(7),
        activity: field(9),
        waiting: field(13),
        tracked: one(field(23)),
        shell: one(field(24)),
        command_id: field(26),
        command_status: field(28),
    }
}

pub(super) fn parse_mission<'a>(field: impl Fn(usize) -> &'a [u8]) -> Mission<'a> {
    Mission {
        id: field(2),
        title: field(3),
        owner: field(4),
        status: field(5),
        update: field(6),
        latest: field(8),
        done: field(9),
        done_time: num(field(10)),
        history_count: num(field(11)),
        history_open: num(field(12)),
        live: num(field(13)),
        goal: field(14),
        filtered: num(field(15)),
    }
}

/// An `L` row: time and kind only with a numeric time and six fields;
/// tabs in the text become two spaces.
pub(super) fn parse_log<'a>(
    record: &'a [u8],
    nf: usize,
    field: impl Fn(usize) -> &'a [u8],
) -> LogLine<'a> {
    let time = field(3);
    let timed = !time.is_empty() && time.iter().all(u8::is_ascii_digit) && nf >= 6;
    let rest = after_tabs(record, if timed { 5 } else { 2 });
    let mut text = Vec::new();
    for &c in rest.unwrap_or(record) {
        if c == b'\t' {
            text.extend_from_slice(b"  ");
        } else {
            text.push(c);
        }
    }
    LogLine {
        time: timed.then(|| field(3)),
        kind: field(5),
        text,
    }
}

pub(super) fn parse(input: &[u8]) -> Board<'_> {
    let mut b = Board::default();
    for record in records(input) {
        let f: Vec<&[u8]> = record.split(|&c| c == b'\t').collect();
        let field = |i: usize| f.get(i - 1).copied().unwrap_or_default();
        let id = field(2);
        match field(1) {
            // Only the first row of a pane counts.
            b"P" if !b.index.contains_key(id) => {
                b.index.insert(id, b.panes.len());
                b.panes.push(parse_pane(field));
            }
            b"B" => {
                b.project = Some(id);
                b.width = num(field(3));
                b.missing = Some(field(4));
            }
            b"M" => b.missions.push(parse_mission(field)),
            b"G" => {
                b.placement.insert(pair(id, field(3)));
            }
            b"H" => {
                b.helpers.insert(id, (field(3), field(4)));
            }
            b"F" => {
                b.keep.insert(id.to_vec());
            }
            b"T" => {
                b.root.insert(id, field(3));
            }
            b"L" => b
                .logs
                .entry(id)
                .or_default()
                .push(parse_log(record, f.len(), field)),
            b"A" => {
                b.kind.insert(id, field(3));
                b.model.insert(id, field(4));
                b.project_of.insert(id, field(5));
                b.role.insert(id, field(6));
            }
            _ => {}
        }
    }
    b
}
