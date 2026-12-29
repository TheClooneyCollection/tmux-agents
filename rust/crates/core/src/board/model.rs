//! Board data model before the snapshot: mission records, ordering, agent
//! status and the web scopes (`bin/tmux_agents_board.py` up to `Snapshot`).
//!
//! Records are JSON objects. Their strings are in mission decode form
//! (`mission::record::decode`), so bytes that are not UTF-8 stay reversible
//! the way Python's surrogateescape keeps them. Git and tmux reads come in as
//! arguments: `Git` for history and documents, a runner for visibility.
use crate::json::{self, Value};
use crate::mission::record::{self, decode};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Display;
use std::fs;
use std::path::{Component, Path};

pub type Record = Vec<(String, Value)>;

const COLUMNS: [&str; 31] = [
    "P",
    "#{pane_id}",
    "#{?@agent,#{@agent},-}",
    "#{pane_dead}",
    "#{?@perm_since,#{@perm_since},-}",
    "#{?@state,#{@state},-}",
    "#{?@parent,#{@parent},-}",
    "#{session_name}",
    "#{?@activity,#{@activity},-}",
    "#{pane_current_path}",
    "#{session_name}:#{window_index}",
    "#{?@attention_since,#{@attention_since},-}",
    "#{?@msg_waiting_since,#{@msg_waiting_since},-}",
    "#{window_id}",
    "#{?@agent_id,#{@agent_id},-}",
    "#{@state_since}",
    "#{@worked}",
    "#{@last_turn}",
    "#{@turns}",
    "#{@turn_start}",
    "#{@started}",
    "#{?@member,#{@member},0}",
    "#{?@tracked,#{@tracked},0}",
    "#{?@shell,#{@shell},0}",
    "-",
    "-",
    "-",
    "-",
    "#{pane_width}",
    "#{@role}",
    "#{@mission}",
];

/// The tmux `list-panes -F` format whose rows the snapshot reads.
pub fn projection() -> String {
    COLUMNS.join("\t")
}

/// Git reads the model needs, supplied by `ta-store` (`board_git`).
pub trait Git {
    fn repo_root(&self, path: &str) -> String;
    /// `{"commits": [...], "docs": [{"path": ..., "source": "branch"}]}`.
    fn history(
        &self,
        repo: &str,
        branch: &str,
        texts: &[String],
        state: &Path,
        slot: &str,
    ) -> Value;
    /// (`repo` or `worktree`, display path), or none when it is not a document.
    fn document(
        &self,
        path: &str,
        repo: &str,
        worktree: &str,
        existing: bool,
    ) -> Option<(String, String)>;
}

/// Runs `tmux ARGS`. None means tmux exited with a failure status.
pub type Run<'a> = dyn Fn(&[String]) -> Option<Vec<u8>> + 'a;

fn s(v: &str) -> Value {
    Value::String(v.to_owned())
}

fn num(v: impl Display) -> Value {
    Value::Number(v.to_string())
}

fn obj(fields: &[(&str, Value)]) -> Value {
    Value::Object(
        fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
    )
}

fn field<'a>(r: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    r.iter().find(|e| e.0 == key).map(|e| &e.1)
}

pub fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(fields) => field(fields, key),
        _ => None,
    }
}

/// Python `dict[key] = value`: an existing key keeps its position.
fn set(r: &mut Record, key: &str, value: Value) {
    match r.iter_mut().find(|e| e.0 == key) {
        Some(entry) => entry.1 = value,
        None => r.push((key.to_owned(), value)),
    }
}

fn text(v: Option<&Value>) -> &str {
    match v {
        Some(Value::String(t)) => t,
        _ => "",
    }
}

fn items(v: Option<&Value>) -> &[Value] {
    match v {
        Some(Value::Array(a)) => a,
        _ => &[],
    }
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::Number(n)) => !matches!(n.parse::<f64>(), Ok(f) if f == 0.0),
        Some(Value::String(t)) => !t.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
        Some(Value::Bool(true)) => true,
    }
}

fn digits(t: &str) -> bool {
    !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())
}

/// A non-negative Python int of any width; orders numerically.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Int(usize, String);

fn int(t: &str) -> Int {
    let t = t.trim_start_matches('0');
    let t = if t.is_empty() { "0" } else { t };
    Int(t.len(), t.to_owned())
}

fn int_value(v: Option<&Value>) -> Int {
    match v {
        Some(Value::String(t) | Value::Number(t)) => int(t),
        _ => int("0"),
    }
}

/// Python `clean` over decode form: escaped bytes stay, NUL becomes a space.
pub fn clean(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\0' {
            match chars.next() {
                Some('\0') | None => out.push(' '),
                Some(byte) => {
                    out.push('\0');
                    out.push(byte);
                }
            }
        } else if c.is_ascii_control() {
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out
}

/// JSON strings hold real NULs; decode form doubles them.
fn escape(t: &str) -> String {
    t.replace('\0', "\0\0")
}

/// Python `repr(float)`.
fn py_float(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x < 0.0 { "-inf" } else { "inf" }.into();
    }
    let mut e = format!("{x:e}");
    // Shortest output can pick either side of an exact 17-digit tie; Python
    // takes the correctly rounded digits there.
    if e.bytes()
        .take_while(|b| *b != b'e')
        .filter(u8::is_ascii_digit)
        .count()
        == 17
    {
        e = format!("{x:.16e}");
    }
    let (mantissa, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let sign = if mantissa.starts_with('-') { "-" } else { "" };
    let d: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let d = match d.trim_end_matches('0') {
        "" => "0".to_owned(),
        trimmed => trimmed.to_owned(),
    };
    let point = exp + 1;
    if point > -4 && point <= 16 {
        let len = d.len() as i32;
        if point <= 0 {
            format!("{sign}0.{}{d}", "0".repeat(-point as usize))
        } else if point >= len {
            format!("{sign}{d}{}.0", "0".repeat((point - len) as usize))
        } else {
            let (a, b) = d.split_at(point as usize);
            format!("{sign}{a}.{b}")
        }
    } else {
        let rest = if d.len() > 1 {
            format!(".{}", &d[1..])
        } else {
            String::new()
        };
        let esign = if exp < 0 { '-' } else { '+' };
        format!("{sign}{}{rest}e{esign}{:02}", &d[..1], exp.abs())
    }
}

fn float_token(t: &str) -> bool {
    t.contains(['.', 'e', 'E'])
}

/// Python `str()` of a number json.loads returned.
fn py_number(t: &str) -> String {
    if float_token(t) {
        return py_float(t.parse().unwrap_or_default());
    }
    let (negative, rest) = t.strip_prefix('-').map_or((false, t), |r| (true, r));
    let magnitude = int(rest).1;
    if negative && magnitude != "0" {
        format!("-{magnitude}")
    } else {
        magnitude
    }
}

/// Python `str()` of a scalar json.loads returned; none for containers.
fn py_str(v: Option<&Value>) -> Option<String> {
    Some(match v? {
        Value::String(t) => t.clone(),
        Value::Number(t) => py_number(t),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        _ => return None,
    })
}

/// json.dumps form of a number json.loads returned.
fn json_number(t: &str) -> Value {
    if float_token(t) {
        let x: f64 = t.parse().unwrap_or_default();
        if x.is_infinite() {
            return num(if x < 0.0 { "-Infinity" } else { "Infinity" });
        }
    }
    num(py_number(t))
}

/// `int(str(v))` when `str(v)` is all ASCII digits.
fn digit_int(v: Option<&Value>) -> Option<Int> {
    py_str(v).filter(|t| digits(t)).map(|t| int(&t))
}

fn lines(path: &Path) -> (Vec<u8>, Vec<String>) {
    let raw = fs::read(path).unwrap_or_default();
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

fn hex12(t: &str, first: &[u8]) -> bool {
    t.len() == 13
        && first.contains(&t.as_bytes()[0])
        && t[1..]
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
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
            let loc = loc.as_str();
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
            markers.push((loc, format!("{prefix}{loc}")));
            let flag = format!("-{scope}q");
            let shown = format!("{prefix}#{{{target}_id}}");
            for arg in [";", "show-options", flag.as_str(), "-t", loc, "@hidden"] {
                args.push(arg.to_owned());
            }
            for arg in [";", "display-message", "-p", "-t", loc, shown.as_str()] {
                args.push(arg.to_owned());
            }
        }
        let raw = run(&args[1..]).ok_or("cannot read local visibility options")?;
        // Quoted options cannot inject a marker. Reject vanished or changed IDs.
        let mut it = raw.split(|b| *b == b'\n');
        for (loc, marker) in &markers {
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
    }
    Ok(hidden)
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

fn quote(b: u8) -> bool {
    matches!(b, b'"' | b'\'' | b'`')
}

/// `[^\s"'`<>()\[\]]` with ASCII `\s`.
fn plain(b: u8) -> bool {
    !(quote(b) || b" \t\n\r\x0b\x0c<>()[]".contains(&b))
}

/// Markdown paths a log text names, quoted or bare (the Python `findall`).
fn log_docs(text: &str) -> Vec<&str> {
    let b = text.as_bytes();
    let md = |end: usize, start: usize| end >= start + 4 && &b[end - 3..end] == b".md";
    let word = |e: usize| e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'_');
    let mut found = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if quote(b[i]) {
            let mut j = i + 1;
            while j < b.len() && !quote(b[j]) && b[j] != b'\n' {
                j += 1;
            }
            if j < b.len() && quote(b[j]) && md(j, i + 1) {
                found.push(&text[i + 1..j]);
                i = j + 1;
            } else {
                i += 1;
            }
        } else if plain(b[i]) {
            let mut k = i;
            while k < b.len() && plain(b[k]) {
                k += 1;
            }
            match (i + 4..=k).rev().find(|&e| md(e, i) && !word(e)) {
                Some(e) => {
                    found.push(&text[i..e]);
                    i = e;
                }
                // A later start in the same run has a subset of these ends.
                None => i = k,
            }
        } else {
            i += 1;
        }
    }
    found
}

/// `os.path.join` of two parts.
fn join(base: &str, path: &str) -> String {
    if path.starts_with('/') || base.is_empty() {
        path.to_owned()
    } else if base.ends_with('/') {
        format!("{base}{path}")
    } else {
        format!("{base}/{path}")
    }
}

fn cwd() -> String {
    std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Commits and documents for one mission.
fn enrich(
    m: &Record,
    raw: &[String],
    repo: &mut String,
    slot: &str,
    state: &Path,
    git: &dyn Git,
    texts: &[String],
) -> (Value, Vec<Value>) {
    let mut worktree = text(field(m, "worktree")).to_owned();
    if !worktree.is_empty() {
        let base = if repo.is_empty() { cwd() } else { repo.clone() };
        worktree = join(&base, &worktree);
        if repo.is_empty() {
            *repo = git.repo_root(&worktree);
        }
    }
    let target = if worktree.is_empty() {
        repo.as_str()
    } else {
        &worktree
    };
    let history = git.history(target, text(field(m, "branch")), texts, state, slot);
    let mut roots = HashMap::new();
    for line in raw {
        if let Some((root @ ("repo" | "worktree"), path)) = line
            .strip_prefix("doc-root=")
            .and_then(|r| r.split_once(':'))
        {
            roots.insert(path.to_owned(), root.to_owned());
        }
    }
    let mut list: Vec<(String, String)> = raw
        .iter()
        .filter_map(|line| Some((line.strip_prefix("doc=")?.to_owned(), "set".to_owned())))
        .collect();
    for doc in items(get(&history, "docs")) {
        list.push((
            text(get(doc, "path")).to_owned(),
            text(get(doc, "source")).to_owned(),
        ));
    }
    for t in texts {
        list.extend(
            log_docs(t)
                .into_iter()
                .map(|p| (p.to_owned(), "log".to_owned())),
        );
    }
    let (mut seen, mut docs) = (HashSet::new(), Vec::new());
    for (path, source) in list {
        let pair = match roots.get(&path) {
            Some(root) if source == "set" => Some((root.clone(), path)),
            _ => git.document(&path, repo, &worktree, source == "log"),
        };
        if let Some((root, path)) = pair {
            if seen.insert((root.clone(), path.clone())) {
                docs.push(obj(&[
                    ("root", s(&root)),
                    ("path", s(&path)),
                    ("source", s(&source)),
                ]));
            }
        }
    }
    let commits = get(&history, "commits").cloned();
    (commits.unwrap_or(Value::Array(Vec::new())), docs)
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
        let (_, raw) = lines(&directory.join(format!("{stem}.mission")));
        let mut m = fields(&raw);
        m.retain(|e| e.0 != "doc" && e.0 != "doc-root");
        let line = |k: &str| {
            let t = text(field(&m, k));
            !t.is_empty() && !t.contains(['\t', '\r', '\n'])
        };
        if !["id", "title", "owner", "status"].into_iter().all(line) {
            continue;
        }
        if text(field(&m, "id")) != stem
            || !["created", "updated"]
                .iter()
                .all(|k| digits(text(field(&m, k))))
        {
            continue;
        }
        let (log_raw, log) = lines(&directory.join(format!("{stem}.log")));
        if field(&m, "goal").is_none() {
            m.push(("goal".into(), s("")));
        }
        let log_value = Value::Array(log.iter().map(|l| s(l)).collect());
        for (k, v) in [
            ("log", log_value),
            ("helpers", num(record::helpers(&log_raw))),
            ("helper_limit", num(&limit)),
            ("latest", s("")),
            ("entries", Value::Array(Vec::new())),
            ("done", s("")),
            ("done_time", num(0)),
            ("docs", Value::Array(Vec::new())),
            ("commits", Value::Array(Vec::new())),
            ("crew", Value::Array(Vec::new())),
            ("ask", s("")),
        ] {
            set(&mut m, k, v);
        }
        // time, author, kind, text
        let mut entries: Vec<[String; 4]> = Vec::new();
        for line in &log {
            let parts: Vec<&str> = line.splitn(4, '\t').collect();
            if parts.len() != 4 || !digits(parts[0]) {
                continue;
            }
            let stamp = int(parts[0]).1;
            let cleaned = clean(parts[3]);
            if parts[2] == "done" {
                set(&mut m, "done", s(&cleaned));
                set(&mut m, "done_time", num(&stamp));
            }
            entries.push([stamp, parts[1].into(), parts[2].into(), cleaned]);
        }
        let mut docs = Vec::new();
        if detailed {
            let texts: Vec<String> = entries.iter().map(|e| e[3].clone()).collect();
            let slot = format!("{}/{stem}", name_of(directory));
            let commits;
            (commits, docs) = enrich(&m, &raw, &mut repo, &slot, state, git, &texts);
            set(&mut m, "commits", commits);
        }
        let mut reports = HashSet::new();
        let mut latest = None;
        for entry in &mut entries {
            if let Some(meta) = metadata(&entry[2], &entry[3]) {
                let summary = field(&meta, "summary");
                entry[3] = clean(&escape(&py_str(summary).unwrap_or_default()));
                let rid = text(field(&meta, "report"));
                let expires = digit_int(field(&meta, "expires")).unwrap_or_else(|| int("0"));
                let time = digit_int(field(&meta, "time"));
                if let (true, Some(time)) = (detailed && hex12(rid, b"rm"), time) {
                    if !reports.contains(rid) && expires > now && report_files(state, rid) == 1 {
                        reports.insert(rid.to_owned());
                        let summary = match summary {
                            Some(Value::Number(t)) => json_number(t),
                            _ => s(&escape(text(summary))),
                        };
                        docs.push(obj(&[
                            ("report", s(rid)),
                            ("summary", summary),
                            ("time", num(time.1)),
                            ("expires", num(&expires.1)),
                            ("source", s("report")),
                        ]));
                    }
                }
            }
            latest = Some(entry[3].clone());
        }
        if let Some(latest) = latest {
            set(&mut m, "latest", s(&latest));
        }
        let entries = entries.into_iter().map(|[time, author, kind, text]| {
            obj(&[
                ("time", num(time)),
                ("author", s(&author)),
                ("kind", s(&kind)),
                ("text", s(&text)),
            ])
        });
        set(&mut m, "entries", Value::Array(entries.collect()));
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

/// Board status of a `projection()` row.
pub fn status(row: &[String], running: bool) -> String {
    if row[4] != "-" {
        return "permission".into();
    }
    if row[12] != "-" {
        return "message waiting".into();
    }
    if row[22] != "1" {
        return "-".into();
    }
    if matches!(row[5].as_str(), "idle" | "done" | "working" | "needs_you") {
        return row[5].replace('_', " ");
    }
    if running { "-" } else { "working" }.into()
}

/// Lenient base64 as Python 3.12 `b64decode` reads it: characters outside
/// the alphabet are skipped and a complete pad ends the input.
fn b64decode(encoded: &str) -> Option<Vec<u8>> {
    if !encoded.is_ascii() {
        return None;
    }
    let mut out = Vec::new();
    let (mut quad, mut left, mut pads) = (0, 0u8, 0);
    for b in encoded.bytes() {
        if b == b'=' {
            pads += 1;
            if quad >= 2 && quad + pads >= 4 {
                return Some(out);
            }
            continue;
        }
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        pads = 0;
        match quad {
            0 => left = v,
            1 => {
                out.push(left << 2 | v >> 4);
                left = v & 0x0f;
            }
            2 => {
                out.push(left << 4 | v >> 2);
                left = v & 0x03;
            }
            _ => out.push(left << 6 | v),
        }
        quad = (quad + 1) % 4;
    }
    (quad == 0).then_some(out)
}

/// The `--model` value in base64 NUL-separated launch arguments.
pub fn model(encoded: &str) -> String {
    let Some(raw) = b64decode(encoded) else {
        return "default".into();
    };
    let end = raw.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
    let args: Vec<String> = raw[..end].split(|b| *b == 0).map(decode).collect();
    let mut value = "default".to_owned();
    for (i, arg) in args.iter().enumerate() {
        if arg == "--model" && i + 1 < args.len() {
            value = args[i + 1].clone();
        } else if let Some(v) = arg.strip_prefix("--model=").filter(|v| !v.is_empty()) {
            value = v.to_owned();
        }
    }
    clean(&value)
}

/// The pane and its ancestors, stopping at an unknown pane or a cycle.
/// `parent` is none for a pane that is not an agent.
pub fn walk<'a>(pane: &'a str, parent: impl Fn(&str) -> Option<&'a str>) -> Vec<&'a str> {
    let mut seen = HashSet::new();
    let mut chain = Vec::new();
    let mut pane = pane;
    while let Some(next) = parent(pane) {
        if !seen.insert(pane) {
            break;
        }
        chain.push(pane);
        pane = next;
    }
    chain
}

/// Agents and their `children`, depth first.
pub fn flatten(agents: &[Value]) -> Vec<&Value> {
    let mut out = Vec::new();
    for agent in agents {
        out.push(agent);
        out.extend(flatten(items(get(agent, "children"))));
    }
    out
}

pub fn mission_needs(m: &Value, project: &Value) -> bool {
    let crew: Vec<&Value> = match get(m, "crew") {
        Some(Value::Array(crew)) => crew.iter().collect(),
        _ => flatten(items(get(project, "agents")))
            .into_iter()
            .filter(|a| get(a, "board_mission") == get(m, "id"))
            .collect(),
    };
    get(m, "needs_you") == Some(&Value::Bool(true))
        || text(get(m, "status")) == "needs-decision"
        || crew.iter().any(|a| text(get(a, "status")) == "needs you")
}

pub fn attention_count(project: &Value) -> usize {
    let missions: Vec<&Value> = items(get(project, "missions"))
        .iter()
        .filter(|m| mission_needs(m, project))
        .collect();
    // Pinned agents can appear in crew through log authorship alone.
    let covered: Vec<&Value> = missions
        .iter()
        .flat_map(|m| items(get(m, "crew")))
        .filter(|a| truthy(get(a, "name")) && text(get(a, "status")) == "needs you")
        .filter_map(|a| get(a, "name"))
        .collect();
    missions.len()
        + flatten(items(get(project, "agents")))
            .into_iter()
            .filter(|a| {
                matches!(text(get(a, "status")), "needs you" | "permission")
                    && !truthy(get(a, "board_mission"))
                    && get(a, "name").is_none_or(|n| !covered.contains(&n))
            })
            .count()
}

/// Build a requested scope from cached `[projects, current, running]`
/// models without changing them.
pub fn web_view(view: &str, name: &str, values: &[Value], taken: f64, stale: bool) -> Value {
    let (projects, current) = (&values[0], &values[1]);
    let object = |v: &Value| match v {
        Value::Object(f) => f.clone(),
        _ => Record::new(),
    };
    let all = items(get(projects, "projects"));
    let current_projects = items(get(current, "projects"));
    let mut data = object(if view != "running" {
        projects
    } else {
        &values[2]
    });
    if view == "current" {
        let names: Vec<_> = current_projects
            .iter()
            .take(1)
            .map(|p| get(p, "project"))
            .collect();
        let mut boards: Vec<Value> = all
            .iter()
            .filter(|p| names.contains(&get(p, "project")))
            .cloned()
            .collect();
        // Only existing mission directories appear in --projects;
        // a start project without one keeps its own current board.
        if boards.is_empty() {
            boards = current_projects.iter().take(1).cloned().collect();
        }
        data = object(projects);
        set(&mut data, "view", s("current"));
        set(&mut data, "projects", Value::Array(boards));
    }
    set(&mut data, "snapshot_time", num(taken.trunc() as i64));
    set(&mut data, "stale", Value::Bool(stale));
    let start = current_projects
        .first()
        .and_then(|p| get(p, "project"))
        .cloned();
    set(&mut data, "start_project", start.unwrap_or_else(|| s("")));
    let index: Vec<Value> = all
        .iter()
        .filter(|p| truthy(get(p, "missions")) || truthy(get(p, "agents")))
        .map(|p| {
            let missions = items(get(p, "missions"));
            let active = missions
                .iter()
                .filter(|m| text(get(m, "status")) != "done")
                .count();
            let project = get(p, "project").cloned().unwrap_or(Value::Null);
            let needs = num(attention_count(p));
            obj(&[
                ("project", project),
                ("active", num(active)),
                ("needs_you", needs),
            ])
        })
        .collect();
    let without = all.len() - index.len();
    set(&mut data, "project_index", Value::Array(index));
    set(&mut data, "projects_without_missions", num(without));
    if view == "project" {
        set(&mut data, "view", s(view));
        let named: Vec<Value> = all
            .iter()
            .filter(|p| get(p, "project") == Some(&s(name)))
            .cloned()
            .collect();
        let known = !named.is_empty();
        set(&mut data, "projects", Value::Array(named));
        set(&mut data, "known", Value::Bool(known));
    }
    Value::Object(data)
}

pub fn tsv(parts: &[&dyn Display]) -> String {
    parts
        .iter()
        .map(|p| p.to_string())
        .collect::<Vec<_>>()
        .join("\t")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::{dumps, Style};
    use std::path::PathBuf;

    struct NoGit;
    impl Git for NoGit {
        fn repo_root(&self, _: &str) -> String {
            String::new()
        }
        fn history(&self, _: &str, _: &str, _: &[String], _: &Path, _: &str) -> Value {
            obj(&[
                ("commits", Value::Array(vec![])),
                ("docs", Value::Array(vec![])),
            ])
        }
        fn document(&self, path: &str, _: &str, _: &str, _: bool) -> Option<(String, String)> {
            Some(("repo".into(), path.into()))
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ta-board-model-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn compact(v: &Value) -> String {
        dumps(v, Style::Compact)
    }

    fn row(cells: &[(usize, &str)]) -> Vec<String> {
        let mut r = vec!["-".to_owned(); 31];
        for (i, v) in cells {
            r[*i] = (*v).into();
        }
        r
    }

    #[test]
    fn family_order_without_root() {
        let rows = [("M1-10", 40), ("M1-2", 20), ("M2", 25), ("M3", 20)]
            .map(|(id, date)| obj(&[("id", s(id)), ("created", s(&date.to_string()))]));
        let ids: Vec<String> = ordered(rows.to_vec(), false)
            .iter()
            .map(|m| text(get(m, "id")).to_owned())
            .collect();
        assert_eq!(ids, ["M2", "M3", "M1-2", "M1-10"]);
    }

    #[test]
    fn record_and_log_contract() {
        let dir = scratch("record");
        let body =
            "id=M1\ntitle=任务\nstatus=active\nowner=test\ncreated=1\nupdated=2\nextra=a=b\n";
        fs::write(dir.join("M1.mission"), body).unwrap();
        let log = [
            "invalid",
            "1\tx\tspawn\tspawned y (worker)",
            "2\ty\treport\t{\"summary\":\"ok\"}",
        ];
        fs::write(dir.join("M1.log"), log.join("\n")).unwrap();
        let (rows, _) = records(&dir, "", &dir, false, b"7", 0, &NoGit);
        let [m] = rows.as_slice() else {
            panic!("{rows:?}")
        };
        let logged: Vec<&str> = items(get(m, "log")).iter().map(|l| text(Some(l))).collect();
        assert_eq!(logged, log);
        assert_eq!(
            (text(get(m, "latest")), text(get(m, "extra"))),
            ("ok", "a=b")
        );
        assert_eq!(text(get(m, "title")), "任务");
        assert_eq!(get(m, "helpers"), Some(&num(1)));
        assert_eq!(get(m, "helper_limit"), Some(&num(7)));
        let entries = items(get(m, "entries"));
        let times: Vec<&Value> = entries.iter().filter_map(|e| get(e, "time")).collect();
        assert_eq!(times, [&num(1), &num(2)]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn created_type_follows_legacy_family_comparison() {
        let dir = scratch("created");
        let missions = [
            ("M1", "done"),
            ("M1-1", "done"),
            ("M1-2", "active"),
            ("M2-10", "active"),
            ("M2-2", "done"),
            ("M3-1", "active"),
        ];
        for (id, status) in missions {
            let body = format!(
                "id={id}\ntitle=test\nowner=test\nstatus={status}\ncreated=17\nupdated=23\nturns=4\n"
            );
            fs::write(dir.join(format!("{id}.mission")), body).unwrap();
        }
        fs::write(dir.join("M1-1.log"), "42\tworker\tdone\tfinished\n").unwrap();
        let (rows, _) = records(&dir, "", &dir, true, b"", 0, &NoGit);
        let created: Vec<String> = rows
            .iter()
            .map(|m| {
                format!(
                    "{}={}",
                    text(get(m, "id")),
                    compact(get(m, "created").unwrap())
                )
            })
            .collect();
        let want = [
            "M3-1=\"17\"",
            "M2-2=\"17\"",
            "M2-10=17",
            "M1=\"17\"",
            "M1-1=17",
            "M1-2=17",
        ];
        assert_eq!(created, want);
        assert!(rows.iter().all(|m| get(m, "turns") == Some(&s("4"))));
        fs::remove_dir_all(dir).unwrap();
    }

    /// The model half of the Python case: updated stays a string and the
    /// done time comes from the log. The snapshot's done sort is T24's.
    #[test]
    fn updated_type_follows_legacy_done_sort() {
        let dir = scratch("updated");
        for (id, status) in [("M1", "active"), ("M2", "done"), ("M3", "done")] {
            let body = format!(
                "id={id}\ntitle=test\nowner=test\nstatus={status}\ncreated=1\nupdated=23\n"
            );
            fs::write(dir.join(format!("{id}.mission")), body).unwrap();
        }
        fs::write(dir.join("M3.log"), "42\tworker\tdone\tfinished\n").unwrap();
        let (rows, _) = records(&dir, "", &dir, true, b"", 0, &NoGit);
        let seen: Vec<String> = rows
            .iter()
            .map(|m| {
                let (id, updated) = (text(get(m, "id")), compact(get(m, "updated").unwrap()));
                format!("{id}={updated}:{}", compact(get(m, "done_time").unwrap()))
            })
            .collect();
        assert_eq!(seen, ["M3=\"23\":42", "M2=\"23\":0", "M1=\"23\":0"]);
        fs::remove_dir_all(dir).unwrap();
    }

    /// The model half of the Python case: the parent walk stops at a cycle
    /// and hidden panes come from tmux markers. Placement is T24's.
    #[test]
    fn cycle_and_hidden_parent() {
        let parents: HashMap<&str, &str> = [("%1", "%2"), ("%2", "%1")].into();
        assert_eq!(walk("%2", |p| parents.get(p).copied()), ["%2", "%1"]);
        assert_eq!(walk("%9", |p| parents.get(p).copied()), Vec::<&str>::new());
        let rows = [
            row(&[(1, "%1"), (13, "@0")]),
            row(&[(1, "%2"), (13, "@0")]),
            row(&[(1, "a0123456789ab"), (13, "@7")]),
        ];
        let calls = std::cell::RefCell::new(Vec::new());
        let run = |args: &[String]| {
            calls.borrow_mut().push(args.join(" "));
            let out = "@hidden 1\nboard-hidden:p1:%1\nboard-hidden:p2:%2\nboard-hidden:w0:@0\n";
            Some(out.as_bytes().to_vec())
        };
        let hidden = hidden_locations(&rows, &run).unwrap();
        assert_eq!(hidden, HashSet::from(["%1".to_owned()]));
        let want = concat!(
            "show-options -pq -t %1 @hidden ; display-message -p -t %1 board-hidden:p1:#{pane_id} ; ",
            "show-options -pq -t %2 @hidden ; display-message -p -t %2 board-hidden:p2:#{pane_id} ; ",
            "show-options -wq -t @0 @hidden ; display-message -p -t @0 board-hidden:w0:#{window_id}"
        );
        assert_eq!(calls.borrow().as_slice(), [want]);
    }

    #[test]
    fn hidden_location_failures() {
        let one = |pane: &str| [row(&[(1, pane), (13, "@1")])];
        let fail = |_: &[String]| -> Option<Vec<u8>> { None };
        assert_eq!(
            hidden_locations(&one("x"), &fail),
            Err("invalid location ID")
        );
        let unread = Err("cannot read local visibility options");
        assert_eq!(hidden_locations(&one("%1"), &fail), unread);
        let short = |_: &[String]| Some(b"@hidden 1\n".to_vec());
        let incomplete = Err("incomplete local visibility options");
        assert_eq!(hidden_locations(&one("%1"), &short), incomplete);
        let extra = |_: &[String]| Some(b"board-hidden:p1:%1\nboard-hidden:w1:@1\nx\n".to_vec());
        let unexpected = Err("unexpected local visibility options");
        assert_eq!(hidden_locations(&one("%1"), &extra), unexpected);
        let none = |_: &[String]| -> Option<Vec<u8>> { panic!("no tmux call without rows") };
        assert_eq!(hidden_locations(&[], &none), Ok(HashSet::new()));
    }

    #[test]
    fn web_view_does_not_change_cached_scope() {
        let mission = obj(&[("status", s("needs-decision"))]);
        let board = obj(&[
            ("project", s("a")),
            ("missions", Value::Array(vec![mission])),
        ]);
        let projects = obj(&[
            ("view", s("projects")),
            ("projects", Value::Array(vec![board])),
        ]);
        let start = obj(&[("project", s("b")), ("missions", Value::Array(vec![]))]);
        let current_projects = Value::Array(vec![start]);
        let current = obj(&[("projects", current_projects.clone())]);
        let before = projects.clone();
        let result = web_view("current", "", &[projects.clone(), current], 42.9, false);
        assert_eq!(get(&result, "projects"), Some(&current_projects));
        let index = compact(get(&result, "project_index").unwrap());
        assert_eq!(index, r#"[{"active":1,"needs_you":1,"project":"a"}]"#);
        assert_eq!(get(&result, "snapshot_time"), Some(&num(42)));
        assert_eq!(get(&result, "start_project"), Some(&s("b")));
        assert_eq!(projects, before);
        let empty = obj(&[("projects", Value::Array(vec![]))]);
        let named = web_view("project", "a", &[projects, empty], 1.0, true);
        assert_eq!(get(&named, "known"), Some(&Value::Bool(true)));
        assert_eq!(get(&named, "view"), Some(&s("project")));
        assert_eq!(get(&named, "start_project"), Some(&s("")));
    }

    #[test]
    fn attention_skips_agents_already_counted_in_crew() {
        let agent = |name: &str, status: &str, mission: &str| {
            obj(&[
                ("name", s(name)),
                ("status", s(status)),
                ("board_mission", s(mission)),
            ])
        };
        let crew = Value::Array(vec![agent("w", "needs you", "")]);
        let children = Value::Array(vec![
            agent("p", "permission", ""),
            agent("q", "needs you", "M2"),
        ]);
        let top = obj(&[
            ("name", s("w")),
            ("status", s("needs you")),
            ("children", children),
        ]);
        let missions = vec![
            obj(&[("id", s("M1")), ("crew", crew)]),
            obj(&[("id", s("M2"))]),
        ];
        let project = obj(&[
            ("missions", Value::Array(missions)),
            ("agents", Value::Array(vec![top])),
        ]);
        // M1 by its crew, M2 by its board agent q, plus the loose p.
        assert_eq!(attention_count(&project), 3);
    }

    #[test]
    fn report_docs_and_log_documents() {
        let dir = scratch("reports");
        let state = dir.join("state");
        fs::create_dir_all(state.join("x/messages")).unwrap();
        fs::write(state.join("x/messages/r0123456789ab.txt"), "").unwrap();
        let body = "id=M5\ntitle=t\nowner=o\nstatus=active\ncreated=1\nupdated=1\ndoc=a.md\ndoc-root=worktree:a.md\n";
        fs::write(dir.join("M5.mission"), body).unwrap();
        let report = r#"{"summary": 1e16, "report": "r0123456789ab", "time": 3, "expires": "0099999999999"}"#;
        let progress = "see `docs/x y.md` and plan.md.txt or b.mdx c.md";
        fs::write(
            dir.join("M5.log"),
            format!("3\tw\treport\t{report}\n4\tw\tprogress\t{progress}\n"),
        )
        .unwrap();
        let (rows, _) = records(&dir, "/r", &state, true, b"x", 10, &NoGit);
        let m = &rows[0];
        assert_eq!(text(get(m, "latest")), progress);
        assert_eq!(get(m, "helper_limit"), Some(&num(5)));
        assert_eq!(text(get(&items(get(m, "entries"))[0], "text")), "1e+16");
        let want = concat!(
            r#"[{"path":"a.md","root":"worktree","source":"set"},"#,
            r#"{"path":"docs/x y.md","root":"repo","source":"log"},"#,
            r#"{"path":"plan.md","root":"repo","source":"log"},"#,
            r#"{"path":"c.md","root":"repo","source":"log"},"#,
            r#"{"expires":99999999999,"report":"r0123456789ab","source":"report","summary":1e+16,"time":3}]"#
        );
        assert_eq!(compact(get(m, "docs").unwrap()), want);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn python_scalars() {
        let cases = [
            ("1e16", "1e+16"),
            ("1e15", "1000000000000000.0"),
            ("0.0001", "0.0001"),
            ("1e-5", "1e-05"),
            ("-0.0", "-0.0"),
            ("2.50", "2.5"),
            ("1E400", "inf"),
            ("-0", "0"),
            ("-12", "-12"),
            ("1.5e-7", "1.5e-07"),
            ("-1034243636303790.25", "-1034243636303790.2"),
        ];
        for (token, want) in cases {
            assert_eq!(py_number(token), want, "{token}");
        }
        assert_eq!(clean("a\0\0b\0\u{ff}\t"), "a b\0\u{ff} ");
        assert_eq!(parse_limit(b"12\nx"), "12");
        assert_eq!(parse_limit(b"012"), "5");
    }

    #[test]
    fn launch_model() {
        let b64 = |raw: &[u8]| {
            const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut out = String::new();
            for chunk in raw.chunks(3) {
                let n = chunk
                    .iter()
                    .enumerate()
                    .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
                for i in 0..4 {
                    let c = A[(n >> (18 - 6 * i) & 63) as usize] as char;
                    out.push(if i <= chunk.len() { c } else { '=' });
                }
            }
            out
        };
        assert_eq!(model(&b64(b"claude\0--model\0opus\0--model=\0\0")), "opus");
        assert_eq!(model(&b64(b"codex\0--model=gpt\tx\0--model")), "gpt x");
        assert_eq!(model(&b64(b"x\0--model\0\xff")), "\0\u{ff}");
        assert_eq!(model(""), "default");
        assert_eq!(model("é"), "default");
        assert_eq!(model("QQ="), "default");
        assert_eq!(b64decode("Q Q = = QUI="), Some(b"A".to_vec()));
        assert_eq!(b64decode("-_QUI=x"), Some(b"AB".to_vec()));
        assert_eq!(b64decode("Q"), None);
    }

    #[test]
    fn row_status() {
        let cells = |perm, state, waiting, tracked| {
            row(&[(4, perm), (5, state), (12, waiting), (22, tracked)])
        };
        assert_eq!(status(&cells("1", "idle", "1", "1"), true), "permission");
        assert_eq!(
            status(&cells("-", "idle", "1", "1"), true),
            "message waiting"
        );
        assert_eq!(status(&cells("-", "idle", "-", "0"), true), "-");
        assert_eq!(
            status(&cells("-", "needs_you", "-", "1"), true),
            "needs you"
        );
        assert_eq!(status(&cells("-", "-", "-", "1"), true), "-");
        assert_eq!(status(&cells("-", "-", "-", "1"), false), "working");
        assert_eq!(tsv(&[&"a", &3]), "a\t3");
        let format = projection();
        assert!(
            format.starts_with("P\t#{pane_id}\t") && format.ends_with("\t#{@role}\t#{@mission}")
        );
    }
}
