//! The pure half of `_migrate_turn_state_locked`: which rows settle.

use super::Bytes;

/// The `list-panes -a -F` format the turn-state migration reads.
pub const TURN_FORMAT: &str =
    "#{pane_id}|#{@tracked}|#{@state}|#{@parent}|#{@perm_since}|#{@asking}|#{@explicit_needs_you}";

/// Pane options of the retired request ledger, unset on every pane.
pub const RETIRED_KEYS: [&str; 5] = [
    "awaiting",
    "waiting_on",
    "request_local_work",
    "request_local_done",
    "request_notify_digest",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TurnRow {
    pub pane: Bytes,
    pub tracked: Bytes,
    pub state: Bytes,
    pub parent: Bytes,
    pub perm: Bytes,
    pub asking: Bytes,
    pub explicit: Bytes,
}

/// `IFS='|' read -r` into `n` variables. The last one takes the rest of
/// the line and loses one trailing `|` when no other `|` is left in it.
pub(crate) fn read_fields(mut line: &[u8], n: usize) -> Vec<Bytes> {
    let mut out = Vec::with_capacity(n);
    for _ in 1..n {
        let i = line.iter().position(|&b| b == b'|').unwrap_or(line.len());
        out.push(line[..i].to_vec());
        line = line.get(i + 1..).unwrap_or_default();
    }
    if let Some(rest) = line.strip_suffix(b"|").filter(|r| !r.contains(&b'|')) {
        line = rest;
    }
    out.push(line.to_vec());
    out
}

/// Rows of the `while read` loop: only newline-terminated lines, and
/// none with an empty pane.
pub fn turn_rows(out: &[u8]) -> Vec<TurnRow> {
    let mut rows = Vec::new();
    for line in out.split_inclusive(|&b| b == b'\n') {
        let Some(line) = line.strip_suffix(b"\n") else {
            break;
        };
        let mut f = read_fields(line, 7).into_iter();
        let mut next = || f.next().unwrap_or_default();
        let row = TurnRow {
            pane: next(),
            tracked: next(),
            state: next(),
            parent: next(),
            perm: next(),
            asking: next(),
            explicit: next(),
        };
        if !row.pane.is_empty() {
            rows.push(row);
        }
    }
    rows
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// Leave the state alone.
    Keep,
    /// `working`: settle to this state if `@activity` is a retired wait.
    IfWaiting(&'static str),
    /// `needs_you` from the ledger alone: settle to this state.
    Settle(&'static str),
}

/// What the migration does to one row's state.
pub fn turn(row: &TurnRow) -> Turn {
    if row.tracked != b"1" {
        return Turn::Keep;
    }
    let terminal = if row.parent.is_empty() {
        "idle"
    } else {
        "done"
    };
    match row.state.as_slice() {
        b"working" => Turn::IfWaiting(terminal),
        b"needs_you"
            if [&row.perm, &row.asking, &row.explicit]
                .iter()
                .all(|v| v.is_empty()) =>
        {
            Turn::Settle(terminal)
        }
        _ => Turn::Keep,
    }
}

/// `case "$activity" in 'waiting for '*)`.
pub fn waiting(activity: &[u8]) -> bool {
    activity.starts_with(b"waiting for ")
}
