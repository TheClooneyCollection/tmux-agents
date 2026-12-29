//! Work accounting transitions from `_agent_work`, as pure functions.
//!
//! Values are the pane's tmux options as bytes, with Perl's string rules:
//! a value is "true" unless empty or `0`, and `^...$` also matches before
//! one trailing newline.
use std::collections::BTreeMap;

/// Option order of the Perl `@keys` list: tmux format, diffs and updates.
pub const KEYS: [&str; 18] = [
    "state",
    "state_since",
    "worked",
    "last_turn",
    "turns",
    "turn_start",
    "turn_work",
    "turn_active",
    "started",
    "perm_since",
    "msg_waiting_since",
    "work_closed",
    "work_restored",
    "agent_id",
    "agent",
    "attention_since",
    "codex_startup_wait",
    "activity",
];

pub type Record = BTreeMap<Vec<u8>, Vec<u8>>;

/// A Perl `die`: its message and the `-e` line it reports.
#[derive(Debug, PartialEq, Eq)]
pub struct Die {
    pub line: u32,
    pub message: &'static str,
}

impl std::fmt::Display for Die {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at -e line {}.", self.message, self.line)
    }
}

const fn die(line: u32, message: &'static str) -> Die {
    Die { line, message }
}
pub const INVALID_PANE: Die = die(4, "invalid pane");
pub const INVALID_CLOCK: Die = die(5, "invalid clock");
pub const INVALID_ID: Die = die(32, "invalid agent id");
pub const INVALID_WAIT: Die = die(77, "invalid wait timestamp");
pub const UNKNOWN_OP: Die = die(85, "unknown accounting operation");
pub const UPDATE_FAILED: Die = die(120, "accounting update failed");
/// Perl line numbers of `die "$!"` sites, for I/O errors.
pub const LINE_WORK_LOCK: u32 = 6;
pub const LINE_TMUX_READ: u32 = 14;
pub const LINE_RECORD_LOCK: u32 = 131;
pub const LINE_RECORD_OPEN: u32 = 154;
pub const LINE_RECORD_CLOSE: u32 = 156;
/// `$found eq $pane` with no tmux row warns under `use warnings`.
pub const NO_ROW_WARNING: &str = "Use of uninitialized value $found in string eq at -e line 17.";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Values([Vec<u8>; KEYS.len()]);

fn index(key: &str) -> usize {
    KEYS.iter().position(|k| *k == key).expect("known key")
}

impl Values {
    pub fn get(&self, key: &str) -> &[u8] {
        &self.0[index(key)]
    }
    pub fn set(&mut self, key: &str, value: impl Into<Vec<u8>>) {
        self.0[index(key)] = value.into();
    }
    pub fn clear(&mut self, key: &str) {
        self.0[index(key)].clear();
    }
    fn truthy(&self, key: &str) -> bool {
        truthy(self.get(key))
    }
    fn number(&self, key: &str) -> bool {
        number(self.get(key))
    }
    fn count(&self, key: &str) -> u64 {
        if self.number(key) {
            numeric(self.get(key))
        } else {
            0
        }
    }
}

/// The `display-message` format: pane id then every key, tab separated.
pub fn format() -> String {
    let mut out = String::from("#{pane_id}");
    for key in KEYS {
        out.push_str("\t#{@");
        out.push_str(key);
        out.push('}');
    }
    out
}

/// Split the tmux row like Perl `split /\t/, $row, 19` after `chomp`.
/// `None` is an empty row; the pane field is returned for the caller to match.
pub fn parse_row(raw: &[u8]) -> Option<(Vec<u8>, Values)> {
    let row = raw.strip_suffix(b"\n").unwrap_or(raw);
    if row.is_empty() {
        return None;
    }
    let mut parts = row.splitn(KEYS.len() + 1, |&b| b == b'\t');
    let found = parts.next().unwrap_or_default().to_vec();
    let mut values = Values::default();
    for (slot, part) in values.0.iter_mut().zip(parts) {
        *slot = part.to_vec();
    }
    Some((found, values))
}

pub fn truthy(v: &[u8]) -> bool {
    !v.is_empty() && v != b"0"
}

/// `/^PATTERN$/`: `$` also matches before a final newline.
fn chomped(v: &[u8]) -> &[u8] {
    v.strip_suffix(b"\n").unwrap_or(v)
}

pub fn number(v: &[u8]) -> bool {
    let v = chomped(v);
    !v.is_empty() && v.iter().all(u8::is_ascii_digit)
}

fn numeric(v: &[u8]) -> u64 {
    chomped(v).iter().fold(0u64, |n, d| {
        n.saturating_mul(10).saturating_add(u64::from(d - b'0'))
    })
}

fn one_of(v: &[u8], words: &[&str]) -> bool {
    words.iter().any(|w| chomped(v) == w.as_bytes())
}

pub fn valid_pane(pane: &[u8]) -> bool {
    pane.len() > 1 && pane[0] == b'%' && number(&pane[1..])
}

pub fn valid_agent_id(id: &[u8]) -> bool {
    let id = chomped(id);
    id.len() == 13
        && id[0] == b'a'
        && id[1..]
            .iter()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Check the clock argument; an empty clock means the injected `time`.
pub fn clock(now: &[u8], time: impl FnOnce() -> u64) -> Result<u64, Die> {
    if now.is_empty() {
        Ok(time())
    } else if number(now) {
        Ok(numeric(now))
    } else {
        Err(INVALID_CLOCK)
    }
}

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
        return Ok(Step::Applied { op });
    }
    match op.as_slice() {
        b"state" => v.set("state", value),
        b"spawn" => {
            v.set("started", now_s.clone());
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
        b"startup-perm" => {
            let reason: &[u8] = if kind == b"claude" {
                b"trust this folder?"
            } else {
                b"waiting for folder trust confirmation"
            };
            if !value.is_empty() {
                if !v.truthy("perm_since") {
                    v.set("perm_since", now_s.clone());
                    v.set("codex_startup_wait", now_s.clone());
                    if v.get("activity").is_empty() {
                        v.set("activity", reason);
                    }
                }
            } else {
                if v.truthy("codex_startup_wait")
                    && v.get("perm_since") == v.get("codex_startup_wait")
                {
                    v.clear("perm_since");
                }
                v.clear("codex_startup_wait");
                if v.get("activity") == reason {
                    v.clear("activity");
                }
            }
        }
        b"perm" | b"message" => {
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
        }
        b"save" => v.set("work_closed", "1"),
        b"checkpoint" => {}
        _ => return Err(UNKNOWN_OP),
    }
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
    Ok(Step::Applied { op })
}

/// One `tmux` argv that sets or unsets every changed option, `;` separated.
pub fn updates(pane: &[u8], before: &Values, after: &Values) -> Vec<Vec<u8>> {
    let mut cmd: Vec<Vec<u8>> = Vec::new();
    for key in KEYS {
        let value = after.get(key);
        if value == before.get(key) {
            continue;
        }
        if !cmd.is_empty() {
            cmd.push(b";".to_vec());
        }
        let flag: &[u8] = if value.is_empty() { b"-pu" } else { b"-p" };
        cmd.extend([b"set-option".to_vec(), flag.to_vec(), b"-t".to_vec()]);
        cmd.push(pane.to_vec());
        cmd.push(format!("@{key}").into_bytes());
        if !value.is_empty() {
            cmd.push(value.to_vec());
        }
    }
    cmd
}

/// Whether the session record is rewritten after this transition. Repeated
/// reports do not rewrite unchanged counters; checkpoints bind the pane ID.
pub fn persists(op: &[u8], before: &Values, after: &Values) -> bool {
    matches!(op, b"save" | b"spawn" | b"checkpoint" | b"restore")
        || ["state_since", "worked", "last_turn", "turns", "turn_start"]
            .iter()
            .any(|k| before.get(k) != after.get(k))
}

/// The record's agent ID, or `None` when no record is written.
pub fn record_id(op: &[u8], value: &[u8], v: &Values) -> Option<Vec<u8>> {
    let id = if v.truthy("agent_id") {
        v.get("agent_id")
    } else if op == b"restore" {
        value
    } else {
        b""
    };
    valid_agent_id(id).then(|| id.to_vec())
}

/// Fold the pane's timing into its session record.
pub fn update_record(r: &mut Record, id: &[u8], pane: &[u8], op: &[u8], now: u64, v: &Values) {
    r.insert(b"agent_id".to_vec(), id.to_vec());
    if !v.get("agent").is_empty() {
        r.insert(b"name".to_vec(), v.get("agent").to_vec());
    }
    // Records split only at the first =; flatten line breaks to prevent keys
    // in activity text from becoming record entries. Preserve literal equals.
    let activity: Vec<u8> = v
        .get("activity")
        .iter()
        .map(|&b| {
            if matches!(b, b'\r' | b'\n' | b'\t') {
                b' '
            } else {
                b
            }
        })
        .collect();
    if activity.is_empty() {
        r.remove(b"activity".as_slice());
    } else {
        r.insert(b"activity".to_vec(), activity);
    }
    for key in [
        "state_since",
        "worked",
        "last_turn",
        "turns",
        "turn_start",
        "started",
    ] {
        if v.number(key) {
            r.insert(key.as_bytes().to_vec(), v.get(key).to_vec());
        } else {
            r.remove(key.as_bytes());
        }
    }
    r.insert(b"pane".to_vec(), pane.to_vec());
    if op == b"save" {
        if !r.get(b"closed".as_slice()).is_some_and(|c| truthy(c)) {
            r.insert(b"closed".to_vec(), now.to_string().into_bytes());
        }
    } else {
        r.remove(b"closed".as_slice());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One pane's options, driven like tests/worked-time.sh with an explicit clock.
    struct Pane {
        v: Values,
        record: Option<Record>,
    }

    impl Pane {
        fn new() -> Self {
            Self {
                v: Values::default(),
                record: None,
            }
        }
        fn with(mut self, key: &str, value: &str) -> Self {
            self.v.set(key, value);
            self
        }
        fn try_op(&mut self, op: &str, value: &str, now: u64) -> Result<Step, Die> {
            let record = self.record.clone();
            apply(
                &mut self.v,
                op.as_bytes(),
                value.as_bytes(),
                now,
                b"codex",
                |_| record,
            )
        }
        fn op(&mut self, op: &str, value: &str, now: u64) -> &mut Self {
            self.try_op(op, value, now).unwrap();
            self
        }
        fn get(&self, key: &str) -> &str {
            std::str::from_utf8(self.v.get(key)).unwrap()
        }
    }

    #[test]
    fn clock_is_injected_or_checked() {
        assert_eq!(clock(b"", || 42), Ok(42));
        assert_eq!(clock(b"100", || 42), Ok(100));
        assert_eq!(clock(b"1x", || 42), Err(INVALID_CLOCK));
        assert_eq!(INVALID_CLOCK.to_string(), "invalid clock at -e line 5.");
    }

    #[test]
    fn launch_wait_is_not_work() {
        let mut p = Pane::new();
        p.op("spawn", "idle", 100).op("end", "idle", 2000);
        assert_eq!((p.get("worked"), p.get("state")), ("0", "idle"));
        assert_eq!(p.get("turn_start"), "");
        p.op("start", "", 3000);
        assert_eq!((p.get("state"), p.get("turn_start")), ("working", "3000"));
        p.op("state", "done", 3007);
        assert_eq!(p.get("worked"), "7");
        p.op("start", "", 4000).op("end", "done", 4010);
        assert_eq!((p.get("worked"), p.get("turns")), ("17", "2"));
    }

    #[test]
    fn repeated_reports_keep_the_interval() {
        let mut p = Pane::new().with("state", "working");
        p.op("state", "working", 100);
        assert_eq!((p.get("turn_start"), p.get("started")), ("100", ""));
        p.op("state", "working", 110).op("report", "", 115);
        assert_eq!(p.get("turn_start"), "100");
        p.op("state", "done", 130);
        assert_eq!(p.get("worked"), "30");
        assert_eq!((p.get("last_turn"), p.get("turns")), ("30", "1"));
        assert_eq!(p.get("state_since"), "130");
        p.op("state", "done", 140);
        assert_eq!((p.get("turns"), p.get("state_since")), ("1", "130"));
    }

    #[test]
    fn pauses_keep_the_turn() {
        let mut p = Pane::new();
        p.op("state", "working", 100).op("perm", "150", 150);
        assert_eq!((p.get("worked"), p.get("turn_start")), ("50", ""));
        assert_eq!(p.get("turn_active"), "1");
        // A repeated permission hook keeps its first timestamp.
        p.op("perm", "170", 170);
        assert_eq!(p.get("perm_since"), "150");
        p.op("perm", "", 200).op("message", "210", 210);
        assert_eq!(p.get("worked"), "60");
        p.op("message", "", 300).op("state", "needs_you", 320);
        assert_eq!((p.get("turns"), p.get("attention_since")), ("0", "320"));
        p.op("state", "needs_you", 330);
        assert_eq!(p.get("attention_since"), "320");
        p.op("report", "", 400).op("end", "done", 410);
        assert_eq!(p.get("worked"), "90");
        assert_eq!((p.get("last_turn"), p.get("turns")), ("90", "1"));
        assert_eq!(p.get("attention_since"), "");
    }

    #[test]
    fn done_idle_and_close_complete_the_turn() {
        for (op, value) in [
            ("state", "idle"),
            ("save", ""),
            ("end-attention", "needs_you"),
        ] {
            let mut p = Pane::new();
            p.op("state", "working", 10).op(op, value, 25);
            assert_eq!((p.get("last_turn"), p.get("turns")), ("15", "1"), "{op}");
            assert_eq!(p.get("turn_active"), "");
        }
        // Done under a permission overlay still completes the turn.
        let mut p = Pane::new();
        p.op("state", "working", 10)
            .op("perm", "20", 20)
            .op("state", "done", 30);
        assert_eq!((p.get("worked"), p.get("turns")), ("10", "1"));
        // Closed work is never working again.
        let mut c = Pane::new();
        c.op("state", "working", 10)
            .op("save", "", 20)
            .op("report", "", 40);
        assert_eq!((c.get("turn_start"), c.get("worked")), ("", "10"));
    }

    #[test]
    fn resume_restores_counters_once() {
        let mut p = Pane::new()
            .with("state", "working")
            .with("turn_start", "5")
            .with("perm_since", "6");
        p.record = Some(Record::from([
            (b"started".to_vec(), b"10".to_vec()),
            (b"worked".to_vec(), b"40".to_vec()),
            (b"turns".to_vec(), b"x".to_vec()),
        ]));
        let id = "a0123456789ab";
        assert_eq!(p.try_op("restore", "bad", 1), Err(INVALID_ID));
        p.op("restore", id, 500);
        assert_eq!((p.get("started"), p.get("worked")), ("10", "40"));
        assert_eq!((p.get("turns"), p.get("last_turn")), ("", ""));
        assert_eq!((p.get("state"), p.get("state_since")), ("done", "500"));
        assert_eq!((p.get("turn_start"), p.get("perm_since")), ("", ""));
        assert_eq!(p.try_op("restore", id, 600), Ok(Step::Skip));
        p.op("start", "", 700).op("end", "done", 720);
        assert_eq!((p.get("worked"), p.get("turns")), ("60", "1"));
    }

    #[test]
    fn spawn_once_then_checkpoint() {
        let mut p = Pane::new();
        assert_eq!(
            p.try_op("spawn", "working", 100),
            Ok(Step::Applied {
                op: b"spawn".to_vec()
            })
        );
        assert_eq!((p.get("started"), p.get("turn_start")), ("100", "100"));
        assert_eq!(
            p.try_op("spawn", "idle", 200),
            Ok(Step::Applied {
                op: b"checkpoint".to_vec()
            })
        );
        assert_eq!((p.get("started"), p.get("state")), ("100", "working"));
    }

    #[test]
    fn startup_permission_belongs_to_detection() {
        let mut p = Pane::new();
        p.op("startup-perm", "on", 50);
        assert_eq!(
            (p.get("perm_since"), p.get("codex_startup_wait")),
            ("50", "50")
        );
        assert_eq!(p.get("activity"), "waiting for folder trust confirmation");
        p.op("startup-perm", "", 60);
        assert_eq!((p.get("perm_since"), p.get("activity")), ("", ""));
        // An explicit hook takes ownership; detection no longer clears it.
        p.op("startup-perm", "on", 70)
            .op("perm", "75", 75)
            .op("startup-perm", "", 80);
        assert_eq!(p.get("perm_since"), "70");
        let mut c = Pane::new().with("activity", "busy");
        apply(&mut c.v, b"startup-perm", b"on", 9, b"claude", |_| None).unwrap();
        assert_eq!(c.get("activity"), "busy");
        let mut c = Pane::new();
        apply(&mut c.v, b"startup-perm", b"on", 9, b"claude", |_| None).unwrap();
        assert_eq!(c.get("activity"), "trust this folder?");
    }

    #[test]
    fn rejects_bad_input() {
        let mut p = Pane::new();
        assert_eq!(p.try_op("perm", "soon", 1), Err(INVALID_WAIT));
        assert_eq!(p.try_op("bogus", "", 1), Err(UNKNOWN_OP));
        assert!(valid_pane(b"%12") && !valid_pane(b"%") && !valid_pane(b"12"));
        assert!(valid_agent_id(b"a0123456789ab") && !valid_agent_id(b"a0123456789aB"));
    }

    #[test]
    fn rows_updates_and_records() {
        assert_eq!(parse_row(b"\n"), None);
        let mut raw = b"%3".to_vec();
        for key in KEYS {
            raw.push(b'\t');
            if key == "activity" {
                raw.extend_from_slice(b"a\tb");
            }
        }
        raw.push(b'\n');
        let (found, before) = parse_row(&raw).unwrap();
        assert_eq!(found, b"%3");
        assert_eq!(before.get("activity"), b"a\tb");
        let mut after = before.clone();
        after.set("state", "done");
        after.clear("activity");
        let cmd: Vec<String> = updates(b"%3", &before, &after)
            .into_iter()
            .map(|a| String::from_utf8(a).unwrap())
            .collect();
        assert_eq!(
            cmd.join(" "),
            "set-option -p -t %3 @state done ; set-option -pu -t %3 @activity"
        );
        assert!(!persists(b"state", &before, &after));
        after.set("state_since", "9");
        assert!(persists(b"state", &before, &after));
        assert_eq!(record_id(b"state", b"", &after), None);
        assert_eq!(
            record_id(b"restore", b"a0123456789ab", &after),
            Some(b"a0123456789ab".to_vec())
        );
        after.set("agent", "w");
        after.set("activity", "x\ny=1");
        after.set("worked", "4");
        let mut r = Record::from([(b"closed".to_vec(), b"0".to_vec())]);
        update_record(&mut r, b"a0123456789ab", b"%3", b"save", 77, &after);
        let text: Vec<String> = r
            .iter()
            .map(|(k, v)| {
                format!(
                    "{}={}",
                    String::from_utf8_lossy(k),
                    String::from_utf8_lossy(v)
                )
            })
            .collect();
        assert_eq!(
            text.join(","),
            "activity=x y=1,agent_id=a0123456789ab,closed=77,name=w,pane=%3,state_since=9,worked=4"
        );
        update_record(&mut r, b"a0123456789ab", b"%3", b"state", 78, &after);
        assert!(!r.contains_key(b"closed".as_slice()));
    }
}
