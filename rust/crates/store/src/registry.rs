//! Server-scoped registry records (`bin/tmux_agents_core.py` `read_record`,
//! `reconcile`, `snapshot`, `registry_rows`, `projected_rows`,
//! `registrations` and the registry branches of `main`).
//!
//! Records keep Python dict semantics: insertion-ordered keys, values compared
//! as Python compares them. tmux is reached only through [`Panes`], so this
//! crate never runs it. Anything Python would turn into a traceback, or bytes
//! this port cannot reproduce exactly, is [`Error::Decline`]: the caller hands
//! the invocation to Python before printing. Writes made before a decline are
//! the idempotent snapshot writes Python repeats.

use crate::{atomic, lock, paths};
use std::{
    fs, io,
    os::unix::fs::FileTypeExt,
    path::{Path, PathBuf},
};
use ta_core::ids::valid_agent_id;
use ta_core::json::{self, Style, Value};

/// A Python dict with string keys.
pub type Map = Vec<(String, Value)>;

#[derive(Debug)]
pub enum Error {
    /// Let Python run this invocation.
    Decline,
    /// tmux failed; its stderr is the message.
    Tmux(String),
    Io(io::Error),
}
impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
impl From<atomic::ReplaceError> for Error {
    fn from(error: atomic::ReplaceError) -> Self {
        match error {
            atomic::ReplaceError::TemporaryRecordError(e) | atomic::ReplaceError::Io(e) => {
                Self::Io(e)
            }
        }
    }
}
pub type Result<T> = std::result::Result<T, Error>;

/// Registry option keys and their pane options, in `OPTIONS` order.
pub const OPTIONS: [(&str, &str); 19] = [
    ("name", "@agent"),
    ("perm_since", "@perm_since"),
    ("state", "@state"),
    ("parent", "@parent"),
    ("activity", "@activity"),
    ("attention_since", "@attention_since"),
    ("msg_waiting_since", "@msg_waiting_since"),
    ("state_since", "@state_since"),
    ("worked", "@worked"),
    ("last_turn", "@last_turn"),
    ("turns", "@turns"),
    ("turn_start", "@turn_start"),
    ("started", "@started"),
    ("member", "@member"),
    ("tracked", "@tracked"),
    ("role", "@role"),
    ("mission", "@mission"),
    ("peers", "@peers"),
    ("last_requester", "@last_requester"),
];
pub const PROCESS: [(&str, &str); 5] = [
    ("agent_id", "@agent_id"),
    ("pid", "pane_pid"),
    ("kind", "pane_current_command"),
    ("cwd", "pane_current_path"),
    ("session", "session_name"),
];
const TAIL: [(&str, &str); 3] = [
    ("dead", "pane_dead"),
    ("shell", "@shell"),
    ("pane_in_mode", "pane_in_mode"),
];
/// Common columns of the picker and board.
pub const COLUMNS: [(usize, &str); 15] = [
    (2, "name"),
    (4, "perm_since"),
    (5, "state"),
    (6, "parent"),
    (8, "activity"),
    (11, "attention_since"),
    (12, "msg_waiting_since"),
    (15, "state_since"),
    (16, "worked"),
    (17, "last_turn"),
    (18, "turns"),
    (19, "turn_start"),
    (20, "started"),
    (21, "member"),
    (22, "tracked"),
];

/// `FIELDS`: every live key and its tmux format field, in snapshot order.
pub fn fields() -> impl Iterator<Item = (&'static str, &'static str)> {
    PROCESS.into_iter().chain(OPTIONS).chain(TAIL)
}

/// `KEYS.get(k, k)`: a tmux field name back to its live key.
pub fn key_of(field: &str) -> &str {
    fields()
        .find(|(_, f)| *f == field)
        .map_or(field, |(key, _)| key)
}

/// `OPTIONS.values()` membership.
pub fn is_option(option: &str) -> bool {
    OPTIONS.iter().any(|(_, o)| *o == option)
}

pub fn get<'a>(map: &'a Map, key: &str) -> Option<&'a Value> {
    map.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// `d[key] = value`: replace in place or append.
pub fn put(map: &mut Map, key: &str, value: Value) {
    match map.iter_mut().find(|(k, _)| k == key) {
        Some(entry) => entry.1 = value,
        None => map.push((key.to_owned(), value)),
    }
}

fn text(value: &str) -> Value {
    Value::String(value.to_owned())
}

fn as_str(value: Option<&Value>) -> Option<&str> {
    match value {
        Some(Value::String(s)) => Some(s),
        _ => None,
    }
}

/// A string-valued key Python would use as `str`; anything else declines.
pub fn string<'a>(map: &'a Map, key: &str) -> Result<&'a str> {
    as_str(get(map, key)).ok_or(Error::Decline)
}

/// Python truthiness.
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n != "0",
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
    }
}

/// Python `==` on JSON values: dicts ignore order, `True == 1`.
pub fn py_eq(a: &Value, b: &Value) -> bool {
    let number = |v: &Value| match v {
        Value::Bool(b) => Some(if *b { "1" } else { "0" }.to_owned()),
        Value::Number(n) => Some(n.clone()),
        _ => None,
    };
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => map_eq(x, y),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| py_eq(a, b))
        }
        (Value::Bool(_) | Value::Number(_), Value::Bool(_) | Value::Number(_)) => {
            number(a) == number(b)
        }
        _ => a == b,
    }
}

pub fn map_eq(a: &Map, b: &Map) -> bool {
    a.len() == b.len()
        && a.iter()
            .all(|(k, v)| get(b, k).is_some_and(|other| py_eq(v, other)))
}

/// `str(value)` for scalars. Containers would print a Python repr.
pub fn py_str(value: &Value) -> Result<String> {
    Ok(match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.clone(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        _ => return Err(Error::Decline),
    })
}

/// Numbers Python would write back unchanged: plain integers only.
fn canonical(value: &Value) -> bool {
    match value {
        Value::Number(n) => {
            let digits = n.strip_prefix('-').unwrap_or(n);
            n != "-0"
                && !digits.is_empty()
                && digits.bytes().all(|b| b.is_ascii_digit())
                && (digits == "0" || !digits.starts_with('0'))
        }
        Value::Array(items) => items.iter().all(canonical),
        Value::Object(fields) => fields.iter().all(|(_, v)| canonical(v)),
        _ => true,
    }
}

/// `clean`: tabs, newlines and carriage returns become spaces.
pub fn clean(value: &str) -> String {
    value.replace(['\t', '\n', '\r'], " ")
}

/// `str.split()` with no separator.
fn py_split(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c))
        .filter(|s| !s.is_empty())
}

pub fn dumps(record: &Map) -> String {
    json::dumps(&Value::Object(record.clone()), Style::Default)
}

/// One pane of a snapshot: `(pane, live, view)`. An empty pane is an
/// already projected board row.
#[derive(Clone, Debug)]
pub struct Row {
    pub pane: String,
    pub live: Map,
    pub view: String,
}

/// The tmux side of a snapshot.
pub trait Panes {
    /// `pane_rows(projection, pane)`, with live values in [`fields`] order.
    fn rows(&mut self, projection: &str, pane: &str) -> Result<Vec<Row>>;
    /// `set_options`: the updated live keys and values.
    fn set(
        &mut self,
        target: &str,
        changes: &[String],
        unset: bool,
    ) -> Result<Vec<(String, String)>>;
}

/// Arguments `set_options` accepts; Python raises on anything else.
pub fn valid_changes(target: &str, changes: &[String], unset: bool) -> bool {
    let pane = target
        .strip_prefix('%')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    let stride = if unset { 1 } else { 2 };
    pane && !changes.is_empty()
        && changes.len().is_multiple_of(stride)
        && changes.chunks(stride).all(|pair| {
            is_option(&pair[0]) && !pair.get(1).is_some_and(|v| v.contains(['\r', '\n', '\t']))
        })
}

/// `read_record`: the record whose `agent_id` matches its file stem, or empty.
pub fn read_record(path: &Path) -> Result<Map> {
    let raw = match fs::read(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(e.into()),
    };
    let raw = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw);
    // json.loads detects UTF-16 and UTF-32 from NUL bytes.
    if raw.iter().take(4).any(|&b| b == 0) {
        return Err(Error::Decline);
    }
    let Ok(text) = std::str::from_utf8(raw) else {
        return Ok(Map::new());
    };
    let Some(value) = json::parse(text) else {
        // Lone surrogates and NaN parse in Python only.
        let lower = text.to_ascii_lowercase();
        if lower.contains("\\ud") || text.contains("NaN") || text.contains("Infinity") {
            return Err(Error::Decline);
        }
        return Ok(Map::new());
    };
    if !canonical(&value) {
        return Err(Error::Decline);
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    match value {
        Value::Object(record) if as_str(get(&record, "agent_id")) == Some(stem) => Ok(record),
        _ => Ok(Map::new()),
    }
}

/// An ordered `dict[str, str]`.
type Index = Vec<(String, String)>;

fn lookup<'a>(index: &'a Index, key: &str) -> Option<&'a str> {
    index
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn insert(index: &mut Index, key: &str, value: &str) {
    match index.iter_mut().find(|(k, _)| k == key) {
        Some(entry) => entry.1 = value.to_owned(),
        None => index.push((key.to_owned(), value.to_owned())),
    }
}

/// `reconcile`. Writers hold `.lock`.
pub fn reconcile(
    root: &Path,
    pane: &str,
    live: &Map,
    ids: &Index,
    changed: &[(String, String)],
    persist: bool,
) -> Result<Map> {
    let aid = lookup(ids, pane).ok_or(Error::Decline)?;
    let path = root.join(format!("{aid}.json"));
    let mut old = read_record(&path)?;
    let address = format!("tmux:{pane}");
    let pid = get(live, "pid").ok_or(Error::Decline)?;
    if as_str(get(&old, "address")) != Some(&address)
        || !get(&old, "pid").is_some_and(|p| py_eq(p, pid))
    {
        old.clear();
    }
    let mut mirror = Map::new();
    for (key, _) in OPTIONS {
        let value = get(live, key).ok_or(Error::Decline)?.clone();
        mirror.push((key.to_owned(), value));
    }
    let parent = string(live, "parent")?;
    put(
        &mut mirror,
        "parent",
        text(lookup(ids, parent).unwrap_or("")),
    );
    let peers = py_split(string(live, "peers")?)
        .filter_map(|p| lookup(ids, p))
        .map(text)
        .collect();
    put(&mut mirror, "peers", Value::Array(peers));
    let mut record = old.clone();
    let previous = match get(&old, "_mirror") {
        Some(Value::Object(fields)) => fields.clone(),
        Some(value) if truthy(value) => return Err(Error::Decline),
        _ => Map::new(),
    };
    for (key, value) in &mirror {
        let differs = get(&previous, key).is_some_and(|p| !py_eq(p, value));
        if changed.iter().any(|(k, _)| k == key) || get(&old, key).is_none() || differs {
            put(&mut record, key, value.clone());
        }
    }
    for (key, _) in PROCESS {
        put(
            &mut record,
            key,
            get(live, key).ok_or(Error::Decline)?.clone(),
        );
    }
    put(&mut record, "address", text(&address));
    put(&mut record, "alive", Value::Bool(true));
    put(&mut record, "_mirror", Value::Object(mirror));
    if persist && !map_eq(&record, &old) {
        atomic::replace(&path, dumps(&record).as_bytes(), None, None)?;
    }
    Ok(record)
}

/// Arguments of `snapshot`.
#[derive(Default)]
pub struct Snap<'a> {
    pub projection: &'a str,
    pub target: &'a str,
    pub changes: &'a [String],
    pub unset: bool,
    pub read: &'a str,
    pub links: bool,
    pub held: bool,
}

/// Records keyed by pane, or by agent ID for direct registrations.
pub type Records = Vec<(String, Map)>;

/// `root.glob('a????????????.json')` narrowed to valid IDs, in directory order.
fn record_files(root: &Path) -> Vec<(PathBuf, String)> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let stem = name.strip_suffix(".json")?;
            valid_agent_id(stem).then(|| (entry.path(), stem.to_owned()))
        })
        .collect()
}

/// `record.get('address', '')` where `.startswith` follows.
fn address(record: &Map) -> Result<&str> {
    match get(record, "address") {
        None => Ok(""),
        Some(Value::String(s)) => Ok(s),
        Some(_) => Err(Error::Decline),
    }
}

/// `snapshot`. Readers use atomic files; writers reconcile and prune under flock.
pub fn snapshot(root: &Path, panes: &mut dyn Panes, snap: &Snap) -> Result<(Vec<Row>, Records)> {
    let _guard = if snap.read.is_empty() && !snap.held {
        Some(lock::locked(&root.join(".lock"), true)?)
    } else {
        None
    };
    let source = if snap.links { "" } else { snap.read };
    let mut rows = panes.rows(snap.projection, source)?;
    let mut ids = Index::new();
    let mut by_id = Index::new();
    for row in &rows {
        if row.pane.is_empty() {
            return Ok((rows, Records::new()));
        }
        let aid = string(&row.live, "agent_id")?;
        let flag = |key| as_str(get(&row.live, key)) == Some("1");
        if valid_agent_id(aid) && !flag("dead") && !flag("shell") {
            insert(&mut ids, &row.pane, aid);
            insert(&mut by_id, aid, &row.pane);
        }
    }
    if snap.read.is_empty() && snap.target.is_empty() {
        for (path, stem) in record_files(root) {
            if lookup(&by_id, &stem).is_none() {
                let record = read_record(&path)?;
                let address = address(&record)?;
                if !address.starts_with("mailbox:") && !address.starts_with("unix:") {
                    fs::remove_file(&path)?;
                }
            }
        }
    }
    let updates = if snap.target.is_empty() {
        Vec::new()
    } else {
        panes.set(snap.target, snap.changes, snap.unset)?
    };
    let only = if snap.read.is_empty() {
        snap.target
    } else {
        snap.read
    };
    let mut records = Records::new();
    for row in &mut rows {
        let pane = row.pane.clone();
        if lookup(&ids, &pane).is_none() || (!only.is_empty() && pane != only) {
            continue;
        }
        if !records.iter().any(|(p, _)| *p == pane) {
            let changed: &[(String, String)] = if pane == snap.target { &updates } else { &[] };
            for (key, value) in changed {
                put(&mut row.live, key, text(value));
            }
            let persist = snap.read.is_empty();
            let record = reconcile(root, &pane, &row.live, &ids, changed, persist)?;
            records.push((pane.clone(), record));
        }
        let record = &records.iter().find(|(p, _)| *p == pane).unwrap().1;
        // Keep display-only edges to retained dead panes in tmux.
        let parent = string(&row.live, "parent")?.to_owned();
        for (key, value) in record {
            put(&mut row.live, key, value.clone());
        }
        let linked = match get(record, "parent") {
            Some(Value::String(id)) => lookup(&by_id, id),
            Some(Value::Array(_) | Value::Object(_)) | None => return Err(Error::Decline),
            _ => None,
        };
        let fallback = if lookup(&ids, &parent).is_some() {
            ""
        } else {
            &parent
        };
        let linked = linked.unwrap_or(fallback).to_owned();
        put(&mut row.live, "parent", text(&linked));
        let Some(Value::Array(peers)) = get(record, "peers") else {
            return Err(Error::Decline);
        };
        let mut joined = Vec::new();
        for peer in peers {
            match peer {
                Value::String(id) => joined.extend(lookup(&by_id, id)),
                Value::Array(_) | Value::Object(_) => return Err(Error::Decline),
                _ => {}
            }
        }
        put(&mut row.live, "peers", text(&joined.join(" ")));
    }
    Ok((rows, records))
}

/// How `registrations` probes a process and finds the socket directory.
pub struct Probe<'a> {
    /// `os.kill(pid, 0)`: `Ok(false)` for ESRCH and EPERM.
    pub alive: &'a dyn Fn(i32) -> io::Result<bool>,
    pub socket_dir: &'a dyn Fn() -> io::Result<PathBuf>,
}

fn kill_zero(pid: i32) -> io::Result<bool> {
    // SAFETY: signal 0 only checks that the process exists.
    if unsafe { libc::kill(pid, 0) } == 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ESRCH | libc::EPERM) => Ok(false),
        _ => Err(error),
    }
}

impl Probe<'static> {
    pub fn system() -> Self {
        Probe {
            alive: &kill_zero,
            socket_dir: &paths::socket_dir,
        }
    }
}

/// `int(record['pid'])` for the forms this port accepts.
fn pid_of(value: Option<&Value>) -> Result<i32> {
    let token = match value {
        Some(Value::Number(n)) => n.as_str(),
        Some(Value::Bool(b)) => return Ok(i32::from(*b)),
        Some(Value::String(s)) => s.trim_matches(|c: char| c.is_ascii_whitespace()),
        _ => return Err(Error::Decline),
    };
    let digits = token.strip_prefix(['-', '+']).unwrap_or(token);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::Decline);
    }
    token
        .strip_prefix('+')
        .unwrap_or(token)
        .parse()
        .map_err(|_| Error::Decline)
}

fn is_socket(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.file_type().is_socket())
}

/// `registrations(root, panes)`: live pane records followed by live direct
/// registrations. Marks dead direct records offline. Caller holds `.lock`.
pub fn registrations(root: &Path, panes: &Records, probe: &Probe) -> Result<Vec<Map>> {
    let mut live: Vec<Map> = panes.iter().map(|(_, r)| r.clone()).collect();
    for (path, stem) in record_files(root) {
        let mut record = read_record(&path)?;
        let address = address(&record)?.to_owned();
        let wrapped = address.starts_with("unix:");
        if !(wrapped || address == format!("mailbox:{stem}")) {
            continue;
        }
        if truthy(get(&record, "alive").ok_or(Error::Decline)?) {
            let socket = Path::new(&address[address.len().min(5)..]);
            let running = (probe.alive)(pid_of(get(&record, "pid"))?)?;
            if !running || (wrapped && !is_socket(socket)) {
                if wrapped && socket == (probe.socket_dir)()?.join(format!("{stem}.sock")) {
                    match fs::remove_file(socket) {
                        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
                        _ => {}
                    }
                }
                put(&mut record, "alive", Value::Bool(false));
                put(&mut record, "peers", Value::Array(Vec::new()));
                put(&mut record, "pid", Value::Null);
                atomic::replace(&path, dumps(&record).as_bytes(), None, None)?;
            }
        }
        if truthy(get(&record, "alive").unwrap()) {
            live.push(record);
        }
    }
    Ok(live)
}

/// Python slice assignment `view[start:end] = items`.
fn splice(view: &mut Vec<String>, start: usize, end: usize, items: Vec<String>) {
    let start = start.min(view.len());
    let end = end.clamp(start, view.len());
    view.splice(start..end, items);
}

/// Python index assignment; an index past the end raises.
fn assign(view: &mut [String], idx: usize, value: &str) -> Result<()> {
    *view.get_mut(idx).ok_or(Error::Decline)? = value.to_owned();
    Ok(())
}

/// `registry_rows`: one snapshot plus direct registrations, under `.lock`.
/// `tmux_set` is a non-empty `TMUX`.
pub fn registry_rows(
    root: &Path,
    action: &str,
    projection: &str,
    panes: &mut dyn Panes,
    probe: &Probe,
    tmux_set: bool,
) -> Result<(Vec<Row>, Records)> {
    let _guard = lock::locked(&root.join(".lock"), true)?;
    let direct = root
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|n| n == "direct")
        && !tmux_set;
    let (mut rows, mut records) = if direct {
        (Vec::new(), Records::new())
    } else {
        let snap = Snap {
            projection,
            held: true,
            ..Snap::default()
        };
        snapshot(root, panes, &snap)?
    };
    if ["json", "board", "list", "names"].contains(&action) {
        for r in registrations(root, &records, probe)? {
            if !address(&r)?.starts_with("unix:") {
                continue;
            }
            let aid = string(&r, "agent_id")?.to_owned();
            match records.iter_mut().find(|(k, _)| *k == aid) {
                Some(entry) => entry.1 = r.clone(),
                None => records.push((aid.clone(), r.clone())),
            }
            if !projection.is_empty() {
                let mut view = vec!["-".to_owned(); projection.split('\t').count()];
                let name = string(&r, "name")?.to_owned();
                let head = vec!["P".into(), aid.clone(), name, "0".into()];
                splice(&mut view, 0, 4, head);
                let cwd = clean(string(&r, "cwd")?);
                let place = ["direct", "-", &cwd, "direct"].map(String::from).to_vec();
                splice(&mut view, 7, 11, place);
                assign(&mut view, 14, &aid)?;
                assign(&mut view, 23, "0")?;
                assign(&mut view, 28, if action == "board" { "80" } else { "0" })?;
                rows.push(Row {
                    pane: aid,
                    live: r,
                    view: view.join("\t"),
                });
            }
        }
    }
    Ok((rows, records))
}

/// `projected_rows`: each row's columns with registry values filled in.
pub fn projected_rows(
    root: &Path,
    action: &str,
    projection: &str,
    panes: &mut dyn Panes,
    probe: &Probe,
    tmux_set: bool,
) -> Result<Vec<Vec<String>>> {
    let (rows, records) = registry_rows(root, action, projection, panes, probe, tmux_set)?;
    let mut out = Vec::new();
    for row in rows {
        let mut view: Vec<String> = row.view.split('\t').map(String::from).collect();
        if records.iter().any(|(k, _)| *k == row.pane) {
            let live = &row.live;
            for (idx, key) in COLUMNS {
                let fallback = match idx {
                    21 | 22 => "0",
                    0..15 => "-",
                    _ => "",
                };
                let value = match get(live, key) {
                    Some(v) if truthy(v) => as_str(Some(v)).ok_or(Error::Decline)?,
                    _ => fallback,
                };
                assign(&mut view, idx, value)?;
            }
            let kind = get(live, "kind");
            let agent = ["claude", "codex"].iter().any(|k| kind == Some(&text(k)));
            if address(live)?.starts_with("unix:") && agent {
                assign(&mut view, 22, "1")?;
            }
            if action == "board" {
                let pair = vec![
                    string(live, "role")?.into(),
                    string(live, "mission")?.into(),
                ];
                splice(&mut view, 29, 31, pair);
            }
        }
        out.push(view);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// An in-memory tmux: pane options are the live values.
    struct Fake {
        panes: Vec<(String, Map)>,
        calls: RefCell<Vec<String>>,
    }

    fn pane(id: &str, aid: &str, pid: &str) -> (String, Map) {
        let mut live: Map = fields().map(|(k, _)| (k.to_owned(), text(""))).collect();
        put(&mut live, "agent_id", text(aid));
        put(&mut live, "pid", text(pid));
        put(&mut live, "kind", text("cat"));
        put(&mut live, "cwd", text("/work"));
        put(&mut live, "session", text("s"));
        put(&mut live, "dead", text("0"));
        put(&mut live, "pane_in_mode", text("0"));
        (id.to_owned(), live)
    }

    impl Panes for Fake {
        fn rows(&mut self, _projection: &str, pane: &str) -> Result<Vec<Row>> {
            self.calls.borrow_mut().push(format!("rows {pane}"));
            Ok(self
                .panes
                .iter()
                .filter(|(id, _)| pane.is_empty() || id == pane)
                .map(|(id, live)| Row {
                    pane: id.clone(),
                    live: live.clone(),
                    view: String::new(),
                })
                .collect())
        }
        fn set(
            &mut self,
            target: &str,
            changes: &[String],
            unset: bool,
        ) -> Result<Vec<(String, String)>> {
            assert!(valid_changes(target, changes, unset));
            self.calls.borrow_mut().push(format!("set {target}"));
            let stride = if unset { 1 } else { 2 };
            let live = &mut self
                .panes
                .iter_mut()
                .find(|(id, _)| id == target)
                .unwrap()
                .1;
            let mut updated = Vec::new();
            for pair in changes.chunks(stride) {
                let key = key_of(&pair[0]).to_owned();
                let value = pair.get(1).cloned().unwrap_or_default();
                put(live, &key, text(&value));
                updated.push((key, value));
            }
            Ok(updated)
        }
    }

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn tempdir(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("ta-registry-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("registry")).unwrap();
        Dir(dir)
    }

    const PARENT: &str = "a000000000001";
    const CHILD: &str = "a000000000002";

    fn fake() -> Fake {
        Fake {
            panes: vec![pane("%0", PARENT, "100"), pane("%1", CHILD, "101")],
            calls: RefCell::new(Vec::new()),
        }
    }
    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }
    fn set(root: &Path, tmux: &mut Fake, target: &str, changes: &[&str], unset: bool) {
        let changes = args(changes);
        let snap = Snap {
            target,
            changes: &changes,
            unset,
            ..Snap::default()
        };
        snapshot(root, tmux, &snap).unwrap();
    }
    fn record(root: &Path, aid: &str) -> Map {
        read_record(&root.join(format!("{aid}.json"))).unwrap()
    }
    fn write(root: &Path, record: &Map) {
        let aid = string(record, "agent_id").unwrap();
        fs::write(root.join(format!("{aid}.json")), dumps(record)).unwrap();
    }

    // agents-core.sh: agent_set, agent_unset and agent_get round trip.
    #[test]
    fn set_unset_and_links() {
        let dir = tempdir("set");
        let root = dir.0.join("registry");
        let mut tmux = fake();
        set(
            &root,
            &mut tmux,
            "%0",
            &["@agent", "main", "@peers", "%1"],
            false,
        );
        let changes = [
            "@agent", "child", "@peers", "%0", "@parent", "%0", "@state", "working",
        ];
        set(&root, &mut tmux, "%1", &changes, false);
        set(
            &root,
            &mut tmux,
            "%1",
            &["@tracked", "1", "@member", "1"],
            false,
        );
        set(&root, &mut tmux, "%0", &["@agent", "renamed"], false);
        set(&root, &mut tmux, "%1", &["@member"], true);
        let child = record(&root, CHILD);
        assert_eq!(string(&child, "parent").unwrap(), PARENT);
        assert_eq!(
            get(&child, "peers"),
            Some(&Value::Array(vec![text(PARENT)]))
        );
        assert_eq!(string(&child, "member").unwrap(), "");
        assert_eq!(string(&child, "address").unwrap(), "tmux:%1");
        // A read resolves links to panes and writes nothing.
        let before = fs::read(root.join(format!("{CHILD}.json"))).unwrap();
        let snap = Snap {
            read: "%1",
            links: true,
            ..Snap::default()
        };
        let (rows, records) = snapshot(&root, &mut tmux, &snap).unwrap();
        assert_eq!(records.len(), 1);
        let live = &rows.iter().find(|r| r.pane == "%1").unwrap().live;
        for (key, want) in [("parent", "%0"), ("peers", "%0"), ("state", "working")] {
            assert_eq!(string(live, key).unwrap(), want);
        }
        assert_eq!(
            fs::read(root.join(format!("{CHILD}.json"))).unwrap(),
            before
        );
        assert_eq!(string(&record(&root, PARENT), "name").unwrap(), "renamed");
    }

    // agents_core.py: test_file_and_stale_process.
    #[test]
    fn file_changes_survive_until_the_process_changes() {
        let dir = tempdir("file");
        let root = dir.0.join("registry");
        let mut tmux = fake();
        set(&root, &mut tmux, "%0", &["@agent", "renamed"], false);
        let mut row = record(&root, PARENT);
        put(&mut row, "name", text("from-file"));
        write(&root, &row);
        let mut name = || {
            let (_, records) = snapshot(&root, &mut tmux, &Snap::default()).unwrap();
            string(&records[0].1, "name").unwrap().to_owned()
        };
        assert_eq!(name(), "from-file");
        put(&mut row, "pid", text("0"));
        write(&root, &row);
        assert_eq!(name(), "renamed");
    }

    // agents_core.py: test_concurrent_updates, run in sequence; the lock
    // inode stays and other keys survive each writer.
    #[test]
    fn writers_keep_independent_keys_and_lock_inode() {
        use std::os::unix::fs::MetadataExt;
        let dir = tempdir("writers");
        let root = dir.0.join("registry");
        let mut tmux = fake();
        set(
            &root,
            &mut tmux,
            "%1",
            &["@parent", "%0", "@peers", "%0"],
            false,
        );
        let inode = fs::metadata(root.join(".lock")).unwrap().ino();
        set(&root, &mut tmux, "%1", &["@mission", "M119"], false);
        set(&root, &mut tmux, "%1", &["@role", "worker"], false);
        let row = record(&root, CHILD);
        assert_eq!(string(&row, "mission").unwrap(), "M119");
        assert_eq!(string(&row, "role").unwrap(), "worker");
        assert_eq!(string(&row, "parent").unwrap(), PARENT);
        assert_eq!(fs::metadata(root.join(".lock")).unwrap().ino(), inode);
    }

    // agents_core.py: test_lock_free_read_and_timeout. Reads take no lock.
    #[test]
    fn reads_skip_the_lock() {
        let dir = tempdir("lock");
        let root = dir.0.join("registry");
        let mut tmux = fake();
        set(&root, &mut tmux, "%1", &["@state", "working"], false);
        let _held = lock::locked(&root.join(".lock"), true).unwrap();
        let snap = Snap {
            read: "%1",
            ..Snap::default()
        };
        let (rows, _) = snapshot(&root, &mut tmux, &snap).unwrap();
        assert_eq!(string(&rows[0].live, "state").unwrap(), "working");
        assert_eq!(tmux.calls.borrow().last().unwrap(), "rows %1");
    }

    // agents-core.sh: a closed pane's record is pruned; mailbox and unix
    // records stay; dead or shell panes have no record.
    #[test]
    fn prune_and_retained_records() {
        let dir = tempdir("prune");
        let root = dir.0.join("registry");
        let mut tmux = fake();
        snapshot(&root, &mut tmux, &Snap::default()).unwrap();
        let mail = "a00000000000a";
        let unix = "a00000000000b";
        for (aid, address) in [
            (mail, format!("mailbox:{mail}")),
            (unix, "unix:/none".into()),
        ] {
            write(
                &root,
                &vec![
                    ("agent_id".into(), text(aid)),
                    ("address".into(), text(&address)),
                ],
            );
        }
        fs::write(root.join("a00000000000c.json"), "not json").unwrap();
        tmux.panes.remove(1);
        put(&mut tmux.panes[0].1, "shell", text("1"));
        let (_, records) = snapshot(&root, &mut tmux, &Snap::default()).unwrap();
        assert!(records.is_empty());
        let mut left: Vec<_> = record_files(&root).into_iter().map(|(_, s)| s).collect();
        left.sort();
        assert_eq!(left, [mail, unix]);
    }

    // registrations: a dead wrapper goes offline and leaves the live list.
    #[test]
    fn registrations_mark_dead_processes() {
        let dir = tempdir("reg");
        let root = dir.0.join("registry");
        let socket = dir.0.join("run");
        fs::create_dir(&socket).unwrap();
        let aid = "a00000000000d";
        let sock = socket.join(format!("{aid}.sock"));
        fs::write(&sock, "").unwrap();
        write(
            &root,
            &vec![
                ("agent_id".into(), text(aid)),
                ("address".into(), text(&format!("unix:{}", sock.display()))),
                ("alive".into(), Value::Bool(true)),
                ("name".into(), text("direct")),
                ("peers".into(), Value::Array(vec![text(PARENT)])),
                ("pid".into(), Value::Number("42".into())),
            ],
        );
        let socket_dir = || Ok(socket.clone());
        let probe = Probe {
            alive: &|pid| Ok(pid == 42),
            socket_dir: &socket_dir,
        };
        // A live pid whose address is not a socket is offline.
        assert!(registrations(&root, &Records::new(), &probe)
            .unwrap()
            .is_empty());
        assert!(!sock.exists());
        let after = fs::read_to_string(root.join(format!("{aid}.json"))).unwrap();
        let tail = r#""alive": false, "name": "direct", "peers": [], "pid": null}"#;
        assert!(after.ends_with(tail), "{after}");
    }

    // board --json direct rows: placeholders and the unix agent flag.
    #[test]
    fn direct_rows_projection() {
        let dir = tempdir("direct");
        let root = dir.0.join("direct/registry");
        fs::create_dir_all(&root).unwrap();
        let sock = dir.0.join("s");
        let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        let aid = "a00000000000e";
        write(
            &root,
            &vec![
                ("agent_id".into(), text(aid)),
                ("address".into(), text(&format!("unix:{}", sock.display()))),
                ("alive".into(), Value::Bool(true)),
                ("name".into(), text("solo")),
                ("pid".into(), Value::Number("7".into())),
                ("kind".into(), text("codex")),
                ("cwd".into(), text("/a\tb")),
                ("role".into(), text("worker")),
                ("mission".into(), text("M1")),
            ],
        );
        let no_dir = || Ok(PathBuf::from("/nonexistent"));
        let probe = Probe {
            alive: &|_| Ok(true),
            socket_dir: &no_dir,
        };
        let mut tmux = fake();
        let fmt = vec!["#{x}"; 31].join("\t");
        let rows = projected_rows(&root, "board", &fmt, &mut tmux, &probe, false).unwrap();
        drop(listener);
        assert!(tmux.calls.borrow().is_empty());
        assert_eq!(rows.len(), 1);
        let view = &rows[0];
        assert_eq!(&view[..4], ["P", aid, "solo", "0"]);
        assert_eq!(&view[7..11], ["direct", "-", "/a b", "direct"]);
        assert_eq!((view[14].as_str(), view[22].as_str()), (aid, "1"));
        assert_eq!(&view[28..31], ["80", "worker", "M1"]);
    }

    #[test]
    fn python_values() {
        assert!(py_eq(&Value::Bool(true), &Value::Number("1".into())));
        let a = vec![("x".into(), text("1")), ("y".into(), text("2"))];
        let b = vec![("y".into(), text("2")), ("x".into(), text("1"))];
        assert!(map_eq(&a, &b));
        assert!(!canonical(&Value::Number("1.0".into())));
        assert!(!canonical(&Value::Number("-0".into())));
        assert_eq!(py_str(&Value::Bool(false)).unwrap(), "False");
        assert!(matches!(py_str(&Value::Array(vec![])), Err(Error::Decline)));
        let split: Vec<_> = py_split("%1\x1f%2\u{a0}%3  ").collect();
        assert_eq!(split, ["%1", "%2", "%3"]);
        assert_eq!(pid_of(Some(&text(" 12 "))).unwrap(), 12);
        assert!(matches!(pid_of(Some(&text("1.5"))), Err(Error::Decline)));
        let mut view = args(&["a", "b"]);
        splice(&mut view, 29, 31, args(&["r", "m"]));
        assert_eq!(view, ["a", "b", "r", "m"]);
        assert!(valid_changes("%1", &args(&["@agent", "x"]), false));
        assert!(!valid_changes("%1", &args(&["@agent", "x\ty"]), false));
        assert!(!valid_changes("%1", &args(&["@nope", "x"]), false));
        assert!(!valid_changes("1", &args(&["@agent"]), true));
        assert!(!valid_changes("%1", &args(&["@agent"]), false));
    }
}
