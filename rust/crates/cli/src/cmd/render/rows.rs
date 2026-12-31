//! Picker output, including the hidden fields consumed by fzf.
use std::io::Write;
use ta_core::list::rows::Row;
use ta_core::list::width::{cells, compact, fit, localname, padded};

fn color(status: &[u8]) -> &'static str {
    match std::str::from_utf8(status).unwrap_or_default() {
        "⚠ permission" => "1;97;41",
        "◆ needs you" | "✉ message waiting" => "1;30;48;5;214",
        "⠿ working" => "38;5;117",
        "○ idle" | "↺ closed" => "38;5;244",
        "✓ done" => "38;5;114",
        _ => "38;5;240",
    }
}

fn body(out: &mut Vec<u8>, r: &Row, width: i64, sep: &[u8]) {
    let display = |s: &[u8], local: bool| {
        if local && r.section == r.project {
            compact(&localname(s, r.project))
        } else {
            compact(s)
        }
    };
    out.extend(padded(&display(r.label, true), 26));
    out.extend(sep);
    write!(out, "  \x1b[{}m", color(r.status)).unwrap();
    out.extend(r.status);
    out.extend(b"\x1b[0m");
    out.extend(padded(b"", width - cells(r.status) + 2));
    if r.member {
        out.extend(b"member of ");
    }
    out.extend(display(r.owner, r.parent_project == r.project));
    out.extend(b"\n  \x1b[38;5;245m");
    let report = match r.report.as_slice() {
        b"" | b"-" => b"no report yet",
        text => text,
    };
    out.extend(padded(&fit(report, 24), 24));
    out.extend(b"  ");
    out.extend(padded(r.timing.as_bytes(), width));
    out.extend(b"  ");
    out.extend(sep);
    out.extend(r.project);
    out.extend(sep);
    out.extend(b"\x1b[0m\x1e");
}

pub fn render(records: &[Row], windows: bool, fields: bool) -> Vec<u8> {
    let width = records.iter().fold(6, |w, r| {
        w.max(cells(r.status)).max(cells(r.timing.as_bytes()))
    });
    let id = if fields { "ID\x1f\x1f" } else { "ID " };
    let hint = if records.is_empty() && !windows {
        " (ctrl-t: all windows)"
    } else {
        ""
    };
    let mut out = format!(
        "{id}{:<26}  {:<width$}  PARENT{hint}\x1e",
        "NAME",
        "STATUS",
        width = width as usize
    )
    .into_bytes();
    let sep: &[u8] = if fields { b"\x1f" } else { b"" };
    let mut last: &[u8] = b"";
    for r in records {
        out.extend(&r.id);
        out.push(b' ');
        if fields {
            out.extend(sep);
            out.extend(r.label);
            out.extend(sep);
        }
        if last != r.section {
            out.extend("\x1b[1;38;5;180m▸ ".as_bytes());
            out.extend(&r.section);
            out.extend(b"\x1b[0m\n");
            last = &r.section;
        }
        out.extend(sep);
        body(&mut out, r, width, sep);
    }
    out
}
