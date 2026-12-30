//! The renderer's preview (`LIST_PREVIEW=1`) and chip (`LIST_CHIP=1`) modes,
//! ported from `bin/tmux-agents-list.awk`.

use crate::units::Outcome;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::process::ExitCode;
use ta_core::list::timefmt::{duration, elapsed, field_is_one, number, numeric};
use ta_core::list::width::preview_lines;

pub fn run(args: &[OsString]) -> Outcome {
    let env = |key: &str| std::env::var_os(key).unwrap_or_default();
    // awk reads extra arguments as input files, and a board hint wins over
    // every mode; leave both to the awk.
    if !args.is_empty() || !env("BOARD_HINT").is_empty() {
        return None;
    }
    let preview = env("LIST_PREVIEW").as_bytes() == b"1";
    // Die on a closed pipe as awk does.
    // SAFETY: the process is single-threaded here and SIG_DFL is a valid
    // disposition, so replacing the SIGPIPE handler has no preconditions.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let mut input = Vec::new();
    if let Err(err) = std::io::stdin().lock().read_to_end(&mut input) {
        eprintln!("tmux-agents-rs: render: {err}");
        return Some(ExitCode::from(2));
    }
    let now = number(env("LIST_NOW").as_bytes());
    let out = if preview {
        preview_header(&input, now, &env("FZF_PREVIEW_COLUMNS"))
    } else {
        chip(&input)
    };
    let mut stdout = std::io::stdout().lock();
    if let Err(err) = stdout.write_all(&out).and_then(|()| stdout.flush()) {
        eprintln!("tmux-agents-rs: render: {err}");
        return Some(ExitCode::from(2));
    }
    Some(ExitCode::SUCCESS)
}

/// awk records: split on newlines, with no empty record after a final one.
fn records(input: &[u8]) -> Vec<&[u8]> {
    if input.is_empty() {
        return Vec::new();
    }
    let input = input.strip_suffix(b"\n").unwrap_or(input);
    input.split(|&b| b == b'\n').collect()
}

fn fields(record: &[u8]) -> Vec<&[u8]> {
    record.split(|&b| b == b'\t').collect()
}

/// The worked time, and whether awk would print it as a number.
fn work(first: &[&[u8]], now: f64) -> (bool, f64) {
    let field = |i: usize| first.get(i - 1).copied().unwrap_or_default();
    // `work` stays the field text unless the running turn is added, which
    // makes it an awk number.
    let mut work_numeric = numeric(field(4));
    let mut work_value = number(field(4));
    if numeric(field(4))
        && numeric(field(7))
        && field(8) == b"working"
        && field(9).is_empty()
        && field(10).is_empty()
        && !field_is_one(field(11))
    {
        let since = number(field(7));
        work_value += if now > since { now - since } else { 0.0 };
        work_numeric = work_value >= 0.0 && work_value.fract() == 0.0;
    }
    if !field_is_one(field(12)) {
        work_numeric = false;
    }
    (work_numeric, work_value)
}

/// The activity text: field 13 onwards, then every later record.
fn activity(first: &[&[u8]], records: &[&[u8]]) -> Vec<u8> {
    let mut activity = first.get(12).copied().unwrap_or_default().to_vec();
    for extra in first.iter().skip(13) {
        activity.push(b' ');
        activity.extend_from_slice(extra);
    }
    for record in records.iter().skip(1) {
        activity.push(b'\n');
        activity.extend_from_slice(record);
    }
    activity
}

fn preview_header(input: &[u8], now: f64, columns: &OsStr) -> Vec<u8> {
    let records = records(input);
    let first = records.first().map(|r| fields(r)).unwrap_or_default();
    let field = |i: usize| first.get(i - 1).copied().unwrap_or_default();
    let (name, start, last, turns) = (field(2), field(3), field(5), field(6));
    let tracked = field_is_one(field(12));
    let (work_numeric, work_value) = work(&first, now);
    let activity = activity(&first, &records);

    let columns = columns.as_bytes();
    let width = if numeric(columns) && number(columns) >= 2.0 {
        number(columns) as i64
    } else {
        40
    };
    let mut out = name.to_vec();
    out.push(b'\n');
    out.extend(preview_lines(&activity, width));
    out.extend_from_slice(b"\nstarted ");
    if numeric(start) {
        out.extend_from_slice(start);
        out.extend_from_slice(" · age ".as_bytes());
        out.extend_from_slice(elapsed(now - number(start)).as_bytes());
    } else {
        out.extend_from_slice("? · age ?".as_bytes());
    }
    out.push(b'\n');
    if tracked {
        let or_unknown = |ok: bool, text: String| if ok { text } else { "?".into() };
        let worked = or_unknown(work_numeric, duration(work_value));
        let last = or_unknown(numeric(last), duration(number(last)));
        let turns = if numeric(turns) { turns } else { b"?" };
        out.extend_from_slice(format!("worked {worked} · last turn {last} · turns ").as_bytes());
        out.extend_from_slice(turns);
    } else {
        out.extend_from_slice(b"tracking -");
    }
    out.extend_from_slice(b"\n\x1b[2m");
    for _ in 0..width {
        out.extend_from_slice("─".as_bytes());
    }
    out.extend_from_slice(b"\x1b[0m\n");
    out
}

struct ChipRow<'a> {
    raw: &'a [u8],
    name: &'a [u8],
    dead: bool,
    state: &'a [u8],
    perm: &'a [u8],
    parent: &'a [u8],
    waiting: &'a [u8],
    member: bool,
    tracked: bool,
    shell: bool,
    startup: bool,
}

fn chip(input: &[u8]) -> Vec<u8> {
    let mut rows: Vec<ChipRow> = Vec::new();
    let mut by_pane: HashMap<&[u8], usize> = HashMap::new();
    for raw in records(input) {
        let f = fields(raw);
        let field = |i: usize| f.get(i - 1).copied().unwrap_or_default();
        if by_pane.contains_key(field(1)) {
            continue;
        }
        by_pane.insert(field(1), rows.len());
        rows.push(ChipRow {
            raw,
            name: field(2),
            dead: field_is_one(field(3)),
            state: field(4),
            perm: field(6),
            parent: field(8),
            waiting: field(10),
            member: field_is_one(field(11)),
            tracked: field_is_one(field(12)),
            shell: field_is_one(field(13)),
            startup: field_is_one(field(14)),
        });
    }

    let waits = live_waits(&rows, &by_pane);
    let mut out = Vec::new();
    for (i, p) in rows.iter().enumerate() {
        let attention = p.tracked && (p.state == b"needs_you" || (p.startup && p.perm != b"-"));
        let shown = (p.parent != b"-" && p.name != b"-")
            || (p.name != b"-" && !p.dead && attention)
            || p.waiting != b"-";
        let member_ok = !p.member
            || (!p.dead
                && (p.perm != b"-" || (p.tracked && p.state == b"needs_you") || p.waiting != b"-"));
        if shown && member_ok {
            out.extend_from_slice(p.raw);
            out.push(b'\t');
            if waits[i].is_empty() {
                out.push(b'-');
            } else {
                out.extend_from_slice(&waits[i]);
            }
            out.push(b'\n');
        }
    }
    out
}

/// The awk `live_waits`: each tracked working agent is named on every
/// ancestor up to the nearest working, dead or shell one.
fn live_waits(rows: &[ChipRow], by_pane: &HashMap<&[u8], usize>) -> Vec<Vec<u8>> {
    let mut waits = vec![Vec::new(); rows.len()];
    for (child, row) in rows.iter().enumerate() {
        if row.dead || row.shell || row.name == b"-" || !row.tracked || row.state != b"working" {
            continue;
        }
        let mut visited = vec![child];
        let mut next = by_pane.get(row.parent).copied();
        while let Some(ancestor) = next.filter(|a| !visited.contains(a)) {
            let up = &rows[ancestor];
            if up.dead || up.shell || up.state == b"working" {
                break;
            }
            visited.push(ancestor);
            let list: &mut Vec<u8> = &mut waits[ancestor];
            if !list.is_empty() {
                list.extend_from_slice(b", ");
            }
            list.extend_from_slice(row.name);
            next = by_pane.get(up.parent).copied();
        }
    }
    waits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(bytes: Vec<u8>) -> String {
        String::from_utf8(bytes).unwrap()
    }

    fn rule(width: usize) -> String {
        format!("\x1b[2m{}\x1b[0m\n", "─".repeat(width))
    }

    #[test]
    fn preview_with_running_turn() {
        let line = "P\tclaude-a\t100\t50\t30\t3\t900\tworking\t\t\t0\t1\tbusy\tdoing";
        let out = text(preview_header(line.as_bytes(), 1000.0, OsStr::new("12")));
        let want = "claude-a\nbusy doing\n\n\nstarted 100 · age 15m\n\
                    worked 2m · last turn 30s · turns 3\n";
        assert_eq!(out, format!("{want}{}", rule(12)));
    }

    #[test]
    fn preview_without_tracking_or_input() {
        let line = "P\tn\t-\t5\t-\t-\t-\t-\t\t\t0\t0\tline one\nline two";
        let out = text(preview_header(line.as_bytes(), 0.0, OsStr::new("x")));
        assert_eq!(
            out,
            format!(
                "n\nline one\nline two\n\nstarted ? · age ?\ntracking -\n{}",
                rule(40)
            )
        );
        let out = text(preview_header(b"", 0.0, OsStr::new("1")));
        assert_eq!(
            out,
            format!("\n\n\n\nstarted ? · age ?\ntracking -\n{}", rule(40))
        );
    }

    #[test]
    fn preview_skips_turn_when_attention_or_permission() {
        let line = "P\tn\t1\t50\t-\t-\t900\tworking\tx\t\t0\t1\t-";
        let out = text(preview_header(line.as_bytes(), 1000.0, OsStr::new("2")));
        assert!(out.contains("worked 50s · last turn ? · turns ?"), "{out}");
        let line = "P\tn\t1\t50\t-\t-\t900\tworking\t\t\t1\t1\t-";
        let out = text(preview_header(line.as_bytes(), 1000.0, OsStr::new("2")));
        assert!(out.contains("worked 50s"), "{out}");
    }

    fn chip_line(pane: &str, name: &str, state: &str, parent: &str, rest: &str) -> String {
        format!("{pane}\t{name}\t0\t{state}\ts\t-\tact\t{parent}\t-\t-\t{rest}")
    }

    #[test]
    fn chip_filters_and_names_live_waits() {
        let lines = [
            chip_line("%1", "main", "idle", "-", "0\t1\t0\t0"),
            chip_line("%2", "mid", "idle", "%1", "0\t1\t0\t0"),
            chip_line("%3", "leaf", "working", "%2", "0\t1\t0\t0"),
            chip_line("%3", "dup", "working", "%2", "0\t1\t0\t0"),
            chip_line("%4", "-", "idle", "-", "0\t1\t0\t0"),
            chip_line("%5", "top", "needs_you", "-", "0\t1\t0\t0"),
            chip_line("%6", "member", "idle", "%1", "1\t1\t0\t0"),
        ];
        let out = text(chip(lines.join("\n").as_bytes()));
        let want = [
            format!("{}\tleaf", lines[1]),
            format!("{}\t-", lines[2]),
            format!("{}\t-", lines[5]),
        ];
        assert_eq!(out, format!("{}\n", want.join("\n")));
    }

    #[test]
    fn chip_waits_stop_at_working_and_cycles() {
        let lines = [
            chip_line("%1", "a", "idle", "%2", "0\t1\t0\t0"),
            chip_line("%2", "b", "idle", "%1", "0\t1\t0\t0"),
            chip_line("%3", "c", "working", "%1", "0\t1\t0\t0"),
            chip_line("%4", "d", "working", "%2", "0\t1\t0\t0"),
        ];
        let out = text(chip(lines.join("\n").as_bytes()));
        assert!(out.contains(&format!("{}\tc, d\n", lines[0])), "{out}");
        assert!(out.contains(&format!("{}\tc, d\n", lines[1])), "{out}");
    }

    #[test]
    fn chip_blank_record_prints() {
        assert_eq!(text(chip(b"\n")), "\t-\n");
        assert_eq!(text(chip(b"")), "");
    }
}
