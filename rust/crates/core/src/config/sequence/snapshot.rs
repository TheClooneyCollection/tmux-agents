//! Save the live main sequence windows back into config lines.
use super::super::projects::{render, short, Bytes, Error, Paths, Project};
use super::{
    conversation, encode, error, fallback, representative, run, string, text, windows, Backend,
    Pane, COMMAND, OWNER, PANE, RESUME, SEEN, SHELL,
};
use crate::json::{self, Value};
use std::collections::{BTreeMap, HashMap};

fn set(
    io: &mut impl Backend,
    window: &[u8],
    p: &Pane,
    key: &str,
    value: &[u8],
) -> Result<(), Error> {
    if p[key] != value {
        run(
            io,
            &[b"set-option", b"-w", b"-t", window, key.as_bytes(), value],
            "window disappeared during snapshot; config unchanged",
        )?;
    }
    Ok(())
}

pub fn snapshot(
    io: &mut impl Backend,
    paths: &Paths<'_>,
    lines: &[Bytes],
    rows: &[Project],
    session: &[u8],
) -> Result<Vec<Bytes>, Error> {
    let groups = windows(io, session, false)?;
    if groups.is_empty() {
        return Err(error(b"empty live snapshot; config unchanged"));
    }
    let history = run(
        io,
        &[b"show-option", b"-qv", b"-t", session, SEEN],
        "session history unavailable; config unchanged",
    )?;
    let Some(Value::Object(entries)) = json::parse(&text(fallback(&history, b"{}"))) else {
        return Err(error(b"invalid session history; config unchanged"));
    };
    let mut seen: BTreeMap<_, _> = entries.into_iter().collect();
    let mut keys = vec![];
    let mut live = HashMap::new();
    let mut by_id = HashMap::new();
    for panes in groups {
        let w = live_window(io, paths, rows, session, &panes)?;
        seen.insert(w.key.clone(), string(&w.window));
        by_id.insert(text(&w.window), w.key.clone());
        keys.push(w.key.clone());
        live.insert(w.key, w.line);
    }
    let mut saved = comments(lines);
    let mut pending = pending(lines, rows, &live, &seen, &by_id);
    saved.extend(pending.remove("").unwrap_or_default());
    for key in keys {
        saved.push(live[&key].clone());
        if let Some(lines) = pending.get(&key) {
            saved.extend_from_slice(lines);
        }
    }
    let updated = encode(Value::Object(seen.into_iter().collect()));
    if updated != history {
        run(
            io,
            &[b"set-option", b"-t", session, SEEN, &updated],
            "cannot retain session history; config unchanged",
        )?;
    }
    Ok(saved)
}

/// One live window: its history key, window id and rendered config line.
struct Live {
    key: String,
    window: Bytes,
    line: Bytes,
}

/// The window options a snapshot keeps, after config and record fallbacks.
struct Entry {
    shell: Bytes,
    command: Bytes,
    resume: Bytes,
}

fn entry(io: &impl Backend, p: &Pane, mains: usize, old: Option<&Project>) -> Entry {
    let shell = if mains > 0 {
        b"0".as_slice()
    } else {
        fallback(
            &p[SHELL],
            if old.is_none_or(|r| r.shell) {
                b"1"
            } else {
                b"0"
            },
        )
    };
    if shell != b"0" {
        let command = fallback(&p[COMMAND], old.map_or(&[], |r| r.command.as_slice()));
        return Entry {
            shell: shell.to_vec(),
            command: command.to_vec(),
            resume: vec![],
        };
    }
    let rec = conversation(io, p, false);
    let resume = fallback(
        &rec.id,
        fallback(&p[RESUME], old.map_or(&[], |r| r.resume.as_slice())),
    );
    Entry {
        shell: shell.to_vec(),
        command: vec![],
        resume: resume.to_vec(),
    }
}

fn tokens(dir: &[u8], home: &[u8], name: &[u8], e: &Entry) -> Vec<Bytes> {
    let mut tokens = vec![short(dir, home), [b"name=".as_slice(), name].concat()];
    if e.shell != b"0" {
        tokens.push(if e.command.is_empty() {
            b"shell".to_vec()
        } else {
            [b"command=".as_slice(), &e.command].concat()
        });
    } else {
        tokens.push(b"role=main".to_vec());
        if !e.resume.is_empty() {
            tokens.push([b"resume=".as_slice(), &e.resume].concat());
        }
    }
    tokens
}

fn live_window(
    io: &mut impl Backend,
    paths: &Paths<'_>,
    rows: &[Project],
    session: &[u8],
    panes: &[Pane],
) -> Result<Live, Error> {
    let window = &panes[0]["window_id"];
    set(io, window, &panes[0], OWNER, session)?;
    let (p, mains) = representative(panes, false);
    let dir = paths.canonical(&p["pane_current_path"]);
    let name = &p["window_name"];
    let old = rows.iter().find(|r| r.directory == dir && r.name == *name);
    let e = entry(io, p, mains, old);
    for (k, v) in [
        (COMMAND, e.command.as_slice()),
        (PANE, p["pane_id"].as_slice()),
        (RESUME, e.resume.as_slice()),
        (SHELL, e.shell.as_slice()),
    ] {
        set(io, window, p, k, v)?;
    }
    let tokens = tokens(&dir, paths.home, name, &e);
    if tokens.iter().flatten().any(|b| b"\r\n\t".contains(b)) {
        return Err(error(b"project fields cannot contain control characters"));
    }
    Ok(Live {
        key: text(&[dir.as_slice(), b"\0", name].concat()),
        window: window.clone(),
        line: render(&tokens, old.map_or(&[], |r| r.comment.as_slice())),
    })
}

/// Blank and comment-only lines, which a snapshot keeps at the top.
fn comments(lines: &[Bytes]) -> Vec<Bytes> {
    lines
        .iter()
        .filter(|line| {
            matches!(
                line.iter().find(|&&b| !b" \t\r\n\x0b\x0c".contains(&b)),
                None | Some(b'#')
            )
        })
        .cloned()
        .collect()
}

/// Pending projects follow the preceding surviving window across renames.
fn pending(
    lines: &[Bytes],
    rows: &[Project],
    live: &HashMap<String, Bytes>,
    seen: &BTreeMap<String, Value>,
    by_id: &HashMap<String, String>,
) -> HashMap<String, Vec<Bytes>> {
    let mut pending: HashMap<String, Vec<Bytes>> = HashMap::new();
    let mut anchor = String::new();
    for row in rows {
        let key = text(&row.key());
        if live.contains_key(&key) {
            anchor = key;
        } else if let Some(id) = seen.get(&key).filter(|v| truthy(v)) {
            if let Value::String(id) = id {
                if let Some(k) = by_id.get(id) {
                    anchor = k.clone();
                }
            }
        } else {
            let line = &lines[row.line];
            pending
                .entry(anchor.clone())
                .or_default()
                .push([line.strip_suffix(b"\n").unwrap_or(line), b"\n"].concat());
        }
    }
    pending
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.parse::<f64>() != Ok(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}
