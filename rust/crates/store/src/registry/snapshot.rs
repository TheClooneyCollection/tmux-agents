//! `snapshot` and `reconcile`: live pane values merged into records.

use super::value::{as_str, py_split, text};
use super::{dumps, get, map_eq, put, py_eq, read_record, string, truthy};
use super::{Error, Map, Panes, Records, Result, Row, Snap, OPTIONS, PROCESS};
use crate::{atomic, lock};
use std::{
    fs,
    path::{Path, PathBuf},
};
use ta_core::ids::valid_agent_id;
use ta_core::json::Value;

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

/// The `_mirror` of the live option values, with parent and peers as IDs.
fn mirror(live: &Map, ids: &Index) -> Result<Map> {
    let mut mirror = Map::new();
    for (key, _) in OPTIONS {
        let value = get(live, key).ok_or(Error::Decline)?.clone();
        mirror.insert(key.to_owned(), value);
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
    Ok(mirror)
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
    let mirror = mirror(live, ids)?;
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

/// `root.glob('a????????????.json')` narrowed to valid IDs, in directory order.
pub(super) fn record_files(root: &Path) -> Vec<(PathBuf, String)> {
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
pub(super) fn address(record: &Map) -> Result<&str> {
    match get(record, "address") {
        None => Ok(""),
        Some(Value::String(s)) => Ok(s),
        Some(_) => Err(Error::Decline),
    }
}

/// Pane to agent ID and back for live agent panes. `None` when the rows are
/// already projected board rows.
fn indexes(rows: &[Row]) -> Result<Option<(Index, Index)>> {
    let mut ids = Index::new();
    let mut by_id = Index::new();
    for row in rows {
        if row.pane.is_empty() {
            return Ok(None);
        }
        let aid = string(&row.live, "agent_id")?;
        let flag = |key| as_str(get(&row.live, key)) == Some("1");
        if valid_agent_id(aid) && !flag("dead") && !flag("shell") {
            insert(&mut ids, &row.pane, aid);
            insert(&mut by_id, aid, &row.pane);
        }
    }
    Ok(Some((ids, by_id)))
}

/// Remove pane records whose agent is gone; direct registrations stay.
fn prune(root: &Path, by_id: &Index) -> Result<()> {
    for (path, stem) in record_files(root) {
        if lookup(by_id, &stem).is_none() {
            let record = read_record(&path)?;
            let address = address(&record)?;
            if !address.starts_with("mailbox:") && !address.starts_with("unix:") {
                fs::remove_file(&path)?;
            }
        }
    }
    Ok(())
}

/// The record's values on the row, with parent and peers as panes again.
fn link(row: &mut Row, record: &Map, ids: &Index, by_id: &Index) -> Result<()> {
    // Keep display-only edges to retained dead panes in tmux.
    let parent = string(&row.live, "parent")?.to_owned();
    for (key, value) in record {
        put(&mut row.live, key, value.clone());
    }
    let linked = match get(record, "parent") {
        Some(Value::String(id)) => lookup(by_id, id),
        Some(Value::Array(_) | Value::Object(_)) | None => return Err(Error::Decline),
        _ => None,
    };
    let fallback = if lookup(ids, &parent).is_some() {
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
            Value::String(id) => joined.extend(lookup(by_id, id)),
            Value::Array(_) | Value::Object(_) => return Err(Error::Decline),
            _ => {}
        }
    }
    put(&mut row.live, "peers", text(&joined.join(" ")));
    Ok(())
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
    let Some((ids, by_id)) = indexes(&rows)? else {
        return Ok((rows, Records::new()));
    };
    if snap.read.is_empty() && snap.target.is_empty() {
        prune(root, &by_id)?;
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
        link(row, record, &ids, &by_id)?;
    }
    Ok((rows, records))
}
