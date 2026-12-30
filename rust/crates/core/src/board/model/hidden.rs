//! Pane and window visibility read from tmux `@hidden` options.
use super::value::{digits, hex12};
use super::Run;
use std::collections::{BTreeSet, HashSet};

/// Appends the tmux commands for one location and returns its marker.
fn location_args(loc: &str, args: &mut Vec<String>) -> Result<String, &'static str> {
    let mut chars = loc.chars();
    let kind = chars.next();
    if !matches!(kind, Some('@' | '%')) || !digits(chars.as_str()) {
        return Err("invalid location ID");
    }
    let (scope, target) = if kind == Some('@') {
        ("w", "window")
    } else {
        ("p", "pane")
    };
    let prefix = format!("board-hidden:{scope}{}:", chars.as_str());
    let flag = format!("-{scope}q");
    let shown = format!("{prefix}#{{{target}_id}}");
    for arg in [";", "show-options", flag.as_str(), "-t", loc, "@hidden"] {
        args.push(arg.to_owned());
    }
    for arg in [";", "display-message", "-p", "-t", loc, shown.as_str()] {
        args.push(arg.to_owned());
    }
    Ok(format!("{prefix}{loc}"))
}

/// Reads one batch's output into `hidden`, rejecting vanished or changed IDs.
fn read_markers(
    raw: &[u8],
    markers: &[(&str, String)],
    hidden: &mut HashSet<String>,
) -> Result<(), &'static str> {
    // Quoted options cannot inject a marker.
    let mut it = raw.split(|b| *b == b'\n');
    for (loc, marker) in markers {
        let value = it.next();
        if value == Some(marker.as_bytes()) {
            continue;
        }
        if it.next() != Some(marker.as_bytes()) {
            return Err("incomplete local visibility options");
        }
        if matches!(value, Some(b"@hidden 1" | b"@hidden true")) {
            hidden.insert((*loc).to_owned());
        }
    }
    if it.collect::<Vec<_>>() != [b""] {
        return Err("unexpected local visibility options");
    }
    Ok(())
}

/// Panes and windows marked `@hidden`. Rows are `projection()` columns.
pub fn hidden_locations(rows: &[Vec<String>], run: &Run) -> Result<HashSet<String>, &'static str> {
    let locations: Vec<&String> = rows
        .iter()
        .filter(|r| !hex12(&r[1], b"a"))
        .flat_map(|r| [&r[1], &r[13]])
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut hidden = HashSet::new();
    for batch in locations.chunks(64) {
        let mut args: Vec<String> = Vec::new();
        let mut markers = Vec::new();
        for loc in batch {
            let marker = location_args(loc, &mut args)?;
            markers.push((loc.as_str(), marker));
        }
        let raw = run(&args[1..]).ok_or("cannot read local visibility options")?;
        read_markers(&raw, &markers, &mut hidden)?;
    }
    Ok(hidden)
}
