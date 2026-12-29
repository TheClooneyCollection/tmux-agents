//! Picker rows from the resolved P/V/R/C/D list protocol.
use super::timefmt::{field_is_one as one, int_string, number, numeric, timecell};
use super::width::waiting_report;
use std::collections::{BTreeMap, HashMap};

type Bytes<'a> = &'a [u8];
// One-based awk field numbers, including missing trailing fields.
type Record<'a> = [Bytes<'a>; 30];
const OFFSET: f64 = 20_000_000_000.0;

pub struct Row<'a> {
    pub rank: f64,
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

#[derive(Default)]
struct Snapshot<'a> {
    order: Vec<Bytes<'a>>,
    panes: HashMap<Bytes<'a>, Record<'a>>,
    visibility: HashMap<Bytes<'a>, Record<'a>>,
    projects: HashMap<Bytes<'a>, Bytes<'a>>,
    closed: BTreeMap<Bytes<'a>, Record<'a>>,
    command_order: Vec<Bytes<'a>>,
    commands: HashMap<Bytes<'a>, Record<'a>>,
}

fn command(p: &Record) -> bool {
    !matches!(p[26], b"" | b"-")
}

fn status<'a>(p: &Record<'a>) -> (f64, Bytes<'a>) {
    if command(p) {
        return (3., p[28]);
    }
    let (rank, text) = match () {
        _ if one(p[4]) => (5., "✗ exited"),
        _ if p[5] != b"-" => (0., "⚠ permission"),
        _ if p[13] != b"-" => (1., "✉ message waiting"),
        _ if one(p[24]) => (3., "shell"),
        _ if !one(p[23]) => (3., "-"),
        _ if p[6] == b"needs_you" => (1., "◆ needs you"),
        _ if p[6] == b"idle" => (3., "○ idle"),
        _ if p[6] == b"done" => (4., "✓ done"),
        _ => (2., "⠿ working"),
    };
    (rank, text.as_bytes())
}

fn attention<'a>(p: &Record<'a>) -> Option<Bytes<'a>> {
    [p[5], p[13]].into_iter().find(|s| *s != b"-")
}

fn timing(p: &Record, now: f64) -> String {
    let wait = attention(p);
    if !one(p[23]) {
        return timecell(now, wait.unwrap_or_default(), b"");
    }
    let since = wait.unwrap_or(if p[6] == b"needs_you" && !numeric(p[16]) {
        p[12]
    } else {
        p[16]
    });
    if numeric(p[17]) && numeric(p[20]) && p[6] == b"working" && wait.is_none() && !one(p[4]) {
        let work = number(p[17]) + (now - number(p[20])).max(0.);
        return timecell(now, since, int_string(work).as_bytes());
    }
    timecell(now, since, p[17])
}

fn visible(p: &Record, v: &Record, prefixed: bool, all: bool, windows: bool) -> Option<bool> {
    let direct = p[2].starts_with(b"a")
        && p[2].len() > 1
        && p[2][1..]
            .iter()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
    let global = one(p[23]) && (p[6] == b"needs_you" || (one(p[29]) && p[5] != b"-"));
    let live = !one(p[4]);
    let named = p[3] != b"-" && (all || p[7] != b"-" || one(p[24]) || (live && global));
    if !direct && !named && p[13] == b"-" {
        return None;
    }
    if live && (p[13] != b"-" || (p[7] != b"-" && p[5] != b"-") || global) {
        return Some(true);
    }
    if !all && one(p[22]) && !prefixed || !direct && !windows && matches!(v[4], b"" | b"0") {
        return None;
    }
    Some(false)
}

fn report(p: &Record, waiting: &[u8], status: &[u8]) -> Vec<u8> {
    let text = if command(p) { p[27] } else { p[9] };
    if status == "✓ done".as_bytes() && !matches!(text, b"" | b"-") {
        return waiting_report(p[6], waiting, &["done · ".as_bytes(), text].concat());
    }
    waiting_report(p[6], waiting, text)
}

// macOS awk walks its associative array by bucket, newest key first.
fn order_commands(keys: &mut [&[u8]]) {
    let mut buckets = 50;
    // Rehashing prepends existing keys, reversing each collision chain.
    while keys.len() > 2 * buckets {
        keys[..2 * buckets].reverse();
        buckets *= 4;
    }
    keys.reverse();
    keys.sort_by_key(|key| {
        key.iter()
            .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(*b))) as usize
            % buckets
    });
}

impl<'a> Snapshot<'a> {
    fn read(input: Bytes<'a>) -> Self {
        let mut s = Self::default();
        for line in input.split(|b| *b == b'\n') {
            let mut r: Record = [b""; 30];
            for (slot, value) in r[1..].iter_mut().zip(line.split(|b| *b == b'\t')) {
                *slot = value;
            }
            match r[1] {
                b"P" => {
                    s.panes.entry(r[2]).or_insert_with(|| {
                        s.order.push(r[2]);
                        r
                    });
                }
                b"V" => {
                    s.visibility.insert(r[2], r);
                }
                b"D" => {
                    s.projects.insert(r[2], r[3]);
                }
                b"R" => {
                    s.closed.insert(r[2], r);
                }
                b"C" => {
                    if s.commands.insert(r[2], r).is_none() {
                        s.command_order.push(r[2]);
                    }
                }
                _ => {}
            }
        }
        s
    }

    fn project(&self, path: &[u8]) -> Bytes<'a> {
        self.projects.get(path).copied().unwrap_or_default()
    }
    fn live(
        &self,
        p: &Record<'a>,
        prefix: &[u8],
        now: f64,
        all: bool,
        windows: bool,
    ) -> Option<Row<'a>> {
        let v = self.visibility.get(p[2]).copied().unwrap_or_default();
        let pinned = visible(p, &v, p[8].starts_with(prefix), all, windows)?;
        let parent = self.panes.get(p[7]);
        let project_of = |r: &Record<'a>| {
            r[8].strip_prefix(prefix)
                .unwrap_or_else(|| self.project(r[10]))
        };
        let project = project_of(p);
        let (rank, status) = status(p);
        let mut row = Row {
            rank,
            section: project.to_vec(),
            id: p[2].to_vec(),
            label: if p[3] == b"-" { p[2] } else { p[3] },
            status,
            owner: parent.map_or(b"-".as_slice(), |r| r[3]),
            report: report(p, v[5], status),
            timing: timing(p, now),
            member: one(p[22]),
            project,
            parent_project: parent.map_or_else(|| self.project(b""), project_of),
        };
        if pinned {
            let since = attention(p).unwrap_or(p[12]);
            row.rank = if numeric(since) { number(since) } else { now } - OFFSET;
            row.section = b"needs you".to_vec();
            let location = self.panes.get(v[3]).map_or(b"".as_slice(), |r| r[11]);
            let sep = " · ".as_bytes();
            let report = if row.report == b"-" {
                b"no report yet".as_slice()
            } else {
                &row.report
            };
            row.report = [location, sep, project, sep, report].concat();
        }
        Some(row)
    }

    fn saved(&self, r: &Record<'a>, now: f64) -> Row<'a> {
        let closed = r[1] == b"R";
        let project = self.project(r[4]);
        let (rank, section, id, status, report, work) = if closed {
            (
                OFFSET - number(r[3]),
                format!("closed ({}) · enter reopens", self.closed.len()).into_bytes(),
                [b"closed:".as_slice(), r[2]].concat(),
                "↺ closed".as_bytes(),
                project,
                r[7],
            )
        } else {
            (
                6.,
                b"commands".to_vec(),
                [b"command:".as_slice(), r[2]].concat(),
                r[8],
                r[7],
                b"".as_slice(),
            )
        };
        Row {
            rank,
            section,
            id,
            label: r[5],
            status,
            owner: r[6],
            report: report.to_vec(),
            timing: timecell(now, r[3], work),
            member: closed && one(r[8]),
            project,
            parent_project: b"",
        }
    }
}

pub fn rows<'a>(
    input: Bytes<'a>,
    prefix: &[u8],
    now: f64,
    all: bool,
    windows: bool,
) -> Vec<Row<'a>> {
    let mut s = Snapshot::read(input);
    order_commands(&mut s.command_order);
    let mut rows: Vec<_> = s
        .order
        .iter()
        .filter_map(|key| s.live(&s.panes[key], prefix, now, all, windows))
        .collect();
    rows.extend(
        s.closed
            .values()
            .chain(s.command_order.iter().map(|k| &s.commands[k]))
            .map(|r| s.saved(r, now)),
    );
    let mut best = HashMap::new();
    for r in &rows {
        let rank = best.entry(r.section.clone()).or_insert(r.rank);
        *rank = rank.min(r.rank);
    }
    rows.sort_by(|a, b| {
        best[&a.section]
            .total_cmp(&best[&b.section])
            .then_with(|| a.section.cmp(&b.section))
            .then_with(|| a.rank.total_cmp(&b.rank))
    });
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_collisions_reverse_at_resize() {
        // Aa and BB have identical awk hashes.
        let mut input = String::from("C\tAa\nC\tBB\n");
        for i in 0..98 {
            input.push_str(&format!("C\tc{i}\n"));
        }
        let collision_order = |input: &str| {
            rows(input.as_bytes(), b"agents-", 0., false, false)
                .into_iter()
                .filter(|r| matches!(r.id.as_slice(), b"command:Aa" | b"command:BB"))
                .map(|r| r.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(collision_order(&input), [b"command:BB", b"command:Aa"]);
        input.push_str("C\tlast\n");
        assert_eq!(collision_order(&input), [b"command:Aa", b"command:BB"]);
    }
}
