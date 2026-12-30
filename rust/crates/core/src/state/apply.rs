//! `apply`: one accounting operation on a pane's values.

use super::{
    number, numeric, one_of, valid_agent_id, Die, Record, Values, INVALID_ID, INVALID_WAIT,
    UNKNOWN_OP,
};

fn effective(v: &Values) -> Vec<u8> {
    if v.truthy("work_closed") {
        b"closed".to_vec()
    } else if v.truthy("perm_since") {
        b"permission".to_vec()
    } else if v.truthy("msg_waiting_since") {
        b"message".to_vec()
    } else if v.truthy("state") {
        v.get("state").to_vec()
    } else {
        b"working".to_vec()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// The transaction applied; `op` is the operation after `spawn` became
    /// `checkpoint` for a pane that already started.
    Applied { op: Vec<u8> },
    /// Perl `exit 0` before any update: a restore already applied.
    Skip,
}

/// `restore`: counters from the session record, the pane done and idle.
fn restore(
    v: &mut Values,
    op: Vec<u8>,
    value: &[u8],
    now_s: Vec<u8>,
    record: impl FnOnce(&[u8]) -> Option<Record>,
) -> Result<Step, Die> {
    if !valid_agent_id(value) {
        return Err(INVALID_ID);
    }
    if v.get("work_restored") == value {
        return Ok(Step::Skip);
    }
    v.set("work_restored", value);
    if let Some(r) = record(value) {
        for key in ["started", "worked", "last_turn", "turns"] {
            match r.get(key.as_bytes()) {
                Some(x) if number(x) => v.set(key, x.clone()),
                _ => v.clear(key),
            }
        }
    }
    v.set("state", "done");
    v.set("state_since", now_s);
    for key in [
        "turn_start",
        "turn_work",
        "turn_active",
        "work_closed",
        "perm_since",
        "msg_waiting_since",
    ] {
        v.clear(key);
    }
    Ok(Step::Applied { op })
}

/// `startup-perm`: the folder-trust wait detected at startup, on or off.
fn startup_perm(v: &mut Values, value: &[u8], now_s: &[u8], kind: &[u8]) {
    let reason: &[u8] = if kind == b"claude" {
        b"trust this folder?"
    } else {
        b"waiting for folder trust confirmation"
    };
    if !value.is_empty() {
        if !v.truthy("perm_since") {
            v.set("perm_since", now_s);
            v.set("codex_startup_wait", now_s);
            if v.get("activity").is_empty() {
                v.set("activity", reason);
            }
        }
    } else {
        if v.truthy("codex_startup_wait") && v.get("perm_since") == v.get("codex_startup_wait") {
            v.clear("perm_since");
        }
        v.clear("codex_startup_wait");
        if v.get("activity") == reason {
            v.clear("activity");
        }
    }
}

/// `perm` and `message`: set or clear a wait timestamp.
fn wait(v: &mut Values, op: &[u8], value: &[u8]) -> Result<(), Die> {
    let key = if op == b"perm" {
        "perm_since"
    } else {
        "msg_waiting_since"
    };
    if !value.is_empty() && !number(value) {
        return Err(INVALID_WAIT);
    }
    // An explicit permission hook takes ownership from startup detection.
    if op == b"perm" {
        v.clear("codex_startup_wait");
    }
    // Permission on repeats must not reset its attention timestamp.
    if !(op == b"perm" && !value.is_empty() && v.truthy(key)) {
        v.set(key, value);
    }
    Ok(())
}

/// The option changes of every operation but `restore`.
fn transition(
    v: &mut Values,
    op: &[u8],
    value: &[u8],
    now_s: &[u8],
    kind: &[u8],
) -> Result<(), Die> {
    match op {
        b"state" => v.set("state", value),
        b"spawn" => {
            v.set("started", now_s);
            v.set("worked", "0");
            v.set("turns", "0");
            v.set("state", value);
        }
        b"report" => {
            v.set("state", "working");
            v.clear("perm_since");
        }
        b"start" => {
            if one_of(v.get("state"), &["needs_you", "idle", "done"]) {
                v.set("state", "working");
            }
            v.clear("perm_since");
        }
        b"end" | b"end-attention" => {
            if !value.is_empty() {
                v.set("state", value);
            }
            if op == b"end" {
                v.clear("perm_since");
            }
        }
        b"startup-perm" => startup_perm(v, value, now_s, kind),
        b"perm" | b"message" => wait(v, op, value)?,
        b"save" => v.set("work_closed", "1"),
        b"checkpoint" => {}
        _ => return Err(UNKNOWN_OP),
    }
    Ok(())
}

/// Attention, worked time and turn counters after a transition from `old`.
fn account(v: &mut Values, op: &[u8], old: &[u8], now: u64, now_s: Vec<u8>) {
    if v.get("state") == b"needs_you" {
        if !v.truthy("attention_since") {
            v.set("attention_since", now_s.clone());
        }
    } else {
        v.clear("attention_since");
    }
    let new = effective(v);
    if v.number("turn_start") && new != b"working" {
        let elapsed = now.saturating_sub(numeric(v.get("turn_start")));
        v.set("worked", (v.count("worked") + elapsed).to_string());
        v.set("turn_work", (v.count("turn_work") + elapsed).to_string());
        v.set("turn_active", "1");
        v.clear("turn_start");
    }
    // A terminal semantic state completes the turn even under an overlay.
    if v.truthy("turn_active")
        && (op == b"end"
            || op == b"end-attention"
            || v.truthy("work_closed")
            || one_of(v.get("state"), &["done", "idle"]))
    {
        let last = if v.number("turn_work") {
            v.get("turn_work").to_vec()
        } else {
            b"0".to_vec()
        };
        v.set("last_turn", last);
        v.set("turns", (v.count("turns") + 1).to_string());
        v.clear("turn_work");
        v.clear("turn_active");
    }
    if new == b"working" && !v.number("turn_start") {
        if !v.truthy("turn_active") {
            v.set("turn_active", "1");
            v.set("turn_work", "0");
        }
        if !v.number("worked") {
            v.set("worked", "0");
        }
        if !v.number("turns") {
            v.set("turns", "0");
        }
        v.set("turn_start", now_s.clone());
    }
    if old != new || !v.number("state_since") {
        v.set("state_since", now_s);
    }
}

/// Apply one operation at `now`. `record` reads a session record by agent ID
/// for `restore`, `None` when the file cannot be opened.
pub fn apply(
    v: &mut Values,
    op: &[u8],
    value: &[u8],
    now: u64,
    kind: &[u8],
    record: impl FnOnce(&[u8]) -> Option<Record>,
) -> Result<Step, Die> {
    let now_s = now.to_string().into_bytes();
    let old = effective(v);
    let op: Vec<u8> = if op == b"spawn" && v.number("started") {
        b"checkpoint".to_vec()
    } else {
        op.to_vec()
    };
    // Never infer an interval from a legacy working state without turn_start.
    if op == b"restore" {
        return restore(v, op, value, now_s, record);
    }
    transition(v, &op, value, &now_s, kind)?;
    account(v, &op, &old, now, now_s);
    Ok(Step::Applied { op })
}
