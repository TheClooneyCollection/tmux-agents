//! Mission records of one directory and their board order.
use super::docs::enrich;
use super::value::{
    clean, digit_int, digits, escape, field, get, hex12, int, int_value, num, obj, s, scalar, set,
    text, Int,
};
use super::{Git, Record};
use crate::json::{self, Value};
use crate::mission::record::{self, decode};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path};

/// Log entry fields: time, author, kind, text.
type Entry = [String; 4];

fn lines(path: &Path) -> (Vec<u8>, Vec<String>) {
    let raw = crate::mission::format::by_name(path, fs::read(path).unwrap_or_default());
    let lines = record::lines(&raw).map(decode).collect();
    (raw, lines)
}

fn files(directory: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let names: Result<Vec<_>, _> = entries.map(|e| e.map(|e| e.file_name())).collect();
    let names = names.unwrap_or_default();
    names
        .into_iter()
        .filter_map(|n| n.into_string().ok())
        .collect()
}

fn fields(lines: &[String]) -> Record {
    let mut result = Record::new();
    for line in lines {
        if let Some((key, value)) = line.split_once('=') {
            set(&mut result, key, s(value));
        }
    }
    result
}

/// JSON log metadata of a report, request or note with a scalar summary.
pub fn metadata(kind: &str, text: &str) -> Option<Record> {
    if !matches!(kind, "report" | "request" | "note") {
        return None;
    }
    match json::parse(text)? {
        Value::Object(f) => matches!(
            field(&f, "summary"),
            Some(Value::String(_) | Value::Number(_))
        )
        .then_some(f),
        _ => None,
    }
}

/// `BOARD_HELPER_LIMIT`: its first line when a positive integer, else 5.
pub fn parse_limit(raw: &[u8]) -> String {
    let first = raw.split(|b| *b == b'\n').next().unwrap_or_default();
    match std::str::from_utf8(first) {
        Ok(t) if record::positive(t) => t.to_owned(),
        _ => "5".to_owned(),
    }
}

/// Python `Path.name`.
fn name_of(directory: &Path) -> String {
    match directory.components().next_back() {
        Some(c @ (Component::Normal(_) | Component::ParentDir)) => {
            c.as_os_str().to_string_lossy().into_owned()
        }
        _ => String::new(),
    }
}

/// Files matching `STATE/*/messages/ID.txt` that are regular, not symlinks.
fn report_files(state: &Path, rid: &str) -> usize {
    let Ok(entries) = fs::read_dir(state) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| {
            let path = e.path().join("messages").join(format!("{rid}.txt"));
            fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file())
        })
        .count()
}

/// The fields and raw lines of a valid `STEM.mission`, else none.
fn read_mission(directory: &Path, stem: &str) -> Option<(Record, Vec<String>)> {
    let (_, raw) = lines(&directory.join(format!("{stem}.mission")));
    let mut m = fields(&raw);
    m.retain(|k, _| k != "doc" && k != "doc-root");
    let line = |k: &str| {
        let t = text(field(&m, k));
        !t.is_empty() && !t.contains(['\t', '\r', '\n'])
    };
    if !["id", "title", "owner", "status"].into_iter().all(line) {
        return None;
    }
    if text(field(&m, "id")) != stem
        || !["created", "updated"]
            .iter()
            .all(|k| digits(text(field(&m, k))))
    {
        return None;
    }
    Some((m, raw))
}

/// The goal and the derived fields every record carries, before entries.
fn base_fields(m: &mut Record, log: &[String], log_raw: &[u8], limit: &str) {
    if field(m, "goal").is_none() {
        m.insert("goal".into(), s(""));
    }
    let log_value = Value::Array(log.iter().map(|l| s(l)).collect());
    for (k, v) in [
        ("log", log_value),
        ("helpers", num(record::helpers(log_raw))),
        ("helper_limit", num(limit)),
        ("latest", s("")),
        ("entries", Value::Array(Vec::new())),
        ("done", s("")),
        ("done_time", num(0)),
        ("docs", Value::Array(Vec::new())),
        ("commits", Value::Array(Vec::new())),
        ("crew", Value::Array(Vec::new())),
        ("ask", s("")),
    ] {
        set(m, k, v);
    }
}

/// Well-formed log lines as entries; a `done` entry sets the done fields.
fn log_entries(log: &[String], m: &mut Record) -> Vec<Entry> {
    let mut entries = Vec::new();
    for line in log {
        let parts: Vec<&str> = line.splitn(4, '\t').collect();
        if parts.len() != 4 || !digits(parts[0]) {
            continue;
        }
        let stamp = int(parts[0]).1;
        let cleaned = clean(parts[3]);
        if parts[2] == "done" {
            set(m, "done", s(&cleaned));
            set(m, "done_time", num(&stamp));
        }
        entries.push([stamp, parts[1].into(), parts[2].into(), cleaned]);
    }
    entries
}

/// Report state shared across one record's entries.
struct Reports<'a> {
    detailed: bool,
    state: &'a Path,
    now: Int,
    seen: HashSet<String>,
}

impl Reports<'_> {
    /// A live report's document, once per report ID.
    fn doc(&mut self, meta: &Record) -> Option<Value> {
        let summary = field(meta, "summary");
        let rid = text(field(meta, "report"));
        let expires = digit_int(field(meta, "expires")).unwrap_or_else(|| int("0"));
        let time = digit_int(field(meta, "time"));
        let (true, Some(time)) = (self.detailed && hex12(rid, b"rm"), time) else {
            return None;
        };
        if self.seen.contains(rid) || expires <= self.now || report_files(self.state, rid) != 1 {
            return None;
        }
        self.seen.insert(rid.to_owned());
        let summary = match summary {
            Some(Value::Number(n)) => Value::Number(n.clone()),
            _ => s(&escape(text(summary))),
        };
        Some(obj(&[
            ("report", s(rid)),
            ("summary", summary),
            ("time", num(time.1)),
            ("expires", num(&expires.1)),
            ("source", s("report")),
        ]))
    }
}

/// Replaces metadata texts by their summaries, adds report documents and
/// returns the latest entry text.
fn summarize(
    entries: &mut [Entry],
    reports: &mut Reports,
    docs: &mut Vec<Value>,
) -> Option<String> {
    let mut latest = None;
    for entry in entries {
        if let Some(meta) = metadata(&entry[2], &entry[3]) {
            let summary = field(&meta, "summary");
            entry[3] = clean(&escape(&scalar(summary).unwrap_or_default()));
            docs.extend(reports.doc(&meta));
        }
        latest = Some(entry[3].clone());
    }
    latest
}

fn entry_values(entries: Vec<Entry>) -> Value {
    let entries = entries.into_iter().map(|[time, author, kind, text]| {
        obj(&[
            ("time", num(time)),
            ("author", s(&author)),
            ("kind", s(&kind)),
            ("text", s(&text)),
        ])
    });
    Value::Array(entries.collect())
}

/// Mission records of one directory. `limit` is the raw
/// `BOARD_HELPER_LIMIT`, `now` the current Unix time in whole seconds.
pub fn records(
    directory: &Path,
    repo: &str,
    state: &Path,
    detailed: bool,
    limit: &[u8],
    now: u64,
    git: &dyn Git,
) -> (Vec<Value>, String) {
    let mut repo = repo.to_owned();
    let limit = parse_limit(limit);
    let now = int(&now.to_string());
    let mut stems: Vec<String> = files(directory)
        .into_iter()
        .filter_map(|n| Some(n.strip_suffix(".mission")?.to_owned()))
        .filter(|stem| record::id(stem).is_some())
        .collect();
    stems.sort_by(|a, b| (a.len(), a).cmp(&(b.len(), b)));
    let mut result = Vec::new();
    for stem in stems {
        let Some((mut m, raw)) = read_mission(directory, &stem) else {
            continue;
        };
        let (log_raw, log) = lines(&directory.join(format!("{stem}.log")));
        base_fields(&mut m, &log, &log_raw, &limit);
        let mut entries = log_entries(&log, &mut m);
        let mut docs = Vec::new();
        if detailed {
            let texts: Vec<String> = entries.iter().map(|e| e[3].clone()).collect();
            let slot = format!("{}/{stem}", name_of(directory));
            let commits;
            (commits, docs) = enrich(&m, &raw, &mut repo, &slot, state, git, &texts);
            set(&mut m, "commits", commits);
        }
        let seen = HashSet::new();
        let now = now.clone();
        let mut reports = Reports {
            detailed,
            state,
            now,
            seen,
        };
        if let Some(latest) = summarize(&mut entries, &mut reports, &mut docs) {
            set(&mut m, "latest", s(&latest));
        }
        set(&mut m, "entries", entry_values(entries));
        set(&mut m, "docs", Value::Array(docs));
        result.push(Value::Object(m));
    }
    (ordered(result, detailed), repo)
}

/// Newest family first, then the higher root number, then the sub-mission
/// suffix. With `legacy_json`, every created after a family's first record
/// becomes a JSON number, the way the Perl board compared it.
pub fn ordered(items: Vec<Value>, legacy_json: bool) -> Vec<Value> {
    let mut items = items;
    let root = |m: &Value| {
        text(get(m, "id"))
            .split('-')
            .next()
            .unwrap_or_default()
            .to_owned()
    };
    let mut dates: HashMap<String, Int> = HashMap::new();
    for m in &mut items {
        let root = root(m);
        let created = int_value(get(m, "created"));
        if legacy_json && dates.contains_key(&root) {
            if let Value::Object(fields) = m {
                set(fields, "created", num(&created.1));
            }
        }
        let low = dates
            .get(&root)
            .map_or(created.clone(), |d| d.clone().min(created));
        dates.insert(root, low);
    }
    for m in &items {
        let id = text(get(m, "id"));
        if !id.contains('-') {
            dates.insert(id.to_owned(), int_value(get(m, "created")));
        }
    }
    let key = |m: &Value| {
        let id = text(get(m, "id"));
        let (root, suffix) = id.split_once('-').unwrap_or((id, ""));
        let number = int(root.get(1..).unwrap_or_default());
        let date = dates.get(root).cloned().unwrap_or_else(|| int("0"));
        (
            std::cmp::Reverse(date),
            std::cmp::Reverse(number),
            int(suffix),
        )
    };
    items.sort_by_cached_key(key);
    items
}
