//! Import legacy queue files into the Maildir-style mailboxes.
use super::{digits, mailbox, store};
use crate::lock::locked;
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use ta_core::ids::valid_agent_id;

/// Split a queue file name into its stem and delivery state.
fn split_state(name: &str) -> Option<(&str, &'static str)> {
    ["msg.sending", "sending", "msg", "undelivered"]
        .into_iter()
        .find_map(|state| {
            name.strip_suffix(&format!(".{state}"))
                .filter(|s| !s.is_empty())
                .map(|s| (s, state))
        })
}

/// The last value of a metadata key, or empty.
fn field<'a>(raw: &'a [u8], key: &[u8]) -> &'a str {
    raw.split(|b| matches!(b, b'\r' | b'\n'))
        .rev()
        .find_map(|line| line.strip_prefix(key))
        .and_then(|b| std::str::from_utf8(b).ok())
        .unwrap_or("")
}

/// The recipient and pane a queue file's metadata names, if deliverable.
fn recipient<'a>(raw: &'a [u8], stem: &'a str, state: &str) -> Option<(&'a str, &'a str)> {
    let aid = field(raw, b"to_id=");
    if !valid_agent_id(aid) {
        return None;
    }
    let pane = field(raw, b"to_pane=")
        .strip_prefix('%')
        .filter(|s| digits(s))
        .or_else(|| stem.rsplit_once('-').map(|(_, s)| s).filter(|s| digits(s)))
        .unwrap_or("");
    if pane.is_empty() && state != "undelivered" {
        return None;
    }
    Some((aid, pane))
}

fn migrate_one(path: &Path, root: &Path, held: &str) -> io::Result<Option<(String, PathBuf)>> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let Some((stem, state)) = split_state(name) else {
        return Ok(None);
    };
    let meta = path.with_file_name(format!("{stem}.meta"));
    if !stem
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        || !path.is_file()
        || !meta.is_file()
    {
        return Ok(None);
    }
    let raw = fs::read(&meta)?;
    let Some((aid, pane)) = recipient(&raw, stem, state) else {
        return Ok(None);
    };
    let peer = format!("%{pane}");
    let _pane = if !pane.is_empty() && held != peer {
        Some(locked(
            &path.with_file_name(format!(".pane-{pane}.lock")),
            false,
        )?)
    } else {
        None
    };
    if !path.is_file() || fs::read(&meta)? != raw {
        return Ok(None);
    }
    let state = if state.ends_with("sending") {
        "msg"
    } else {
        state
    };
    let source = Source {
        path,
        meta: &meta,
        raw: &raw,
    };
    let Some(relative) = import(&source, root, aid, stem, state)? else {
        return Ok(None);
    };
    Ok((state == "msg").then_some((peer, relative)))
}

/// A legacy queue file and its metadata, as read under the pane lock.
struct Source<'a> {
    path: &'a Path,
    meta: &'a Path,
    raw: &'a [u8],
}

/// Store the file in the recipient's mailbox unless it conflicts there.
fn import(
    source: &Source<'_>,
    root: &Path,
    aid: &str,
    stem: &str,
    state: &str,
) -> io::Result<Option<PathBuf>> {
    let dir = mailbox(root, aid)?;
    let relative = Path::new(aid).join(format!("new/{stem}.{state}"));
    let dest = root.join(&relative);
    let body = fs::read(source.path)?;
    let _publish = locked(&dir.join(".publish.lock"), true)?;
    if dir.join(format!("cur/{stem}.msg")).exists() {
        return Ok(None);
    }
    for suffix in ["msg", "sending", "msg.sending", "undelivered"] {
        let other = dest.with_file_name(format!("{stem}.{suffix}"));
        if other.exists() && (other != dest || fs::read(other)? != body) {
            return Ok(None);
        }
    }
    let side = dest.with_extension("meta");
    if side.exists() && fs::read(side)? != source.raw {
        return Ok(None);
    }
    if !dest.exists() {
        store(&dir, stem, state, &body, source.raw)?;
    }
    fs::remove_file(source.path)?;
    fs::remove_file(source.meta)?;
    Ok(Some(relative))
}

pub fn migrate(queue: &Path, root: &Path, held: &str) -> io::Result<Vec<(String, PathBuf)>> {
    let _import = locked(&queue.join(".import.lock"), true)?;
    let mut files = fs::read_dir(queue)?
        .map(|e| e.map(|e| e.path()))
        .collect::<io::Result<Vec<_>>>()?;
    files.sort();
    let mut rows = Vec::new();
    for path in files {
        match migrate_one(&path, root, held) {
            Ok(Some(row)) => rows.push(row),
            Err(e) if e.kind() != io::ErrorKind::WouldBlock => {
                eprintln!("tmux-ask: cannot import {}: {e}", path.display())
            }
            _ => (),
        }
    }
    Ok(rows)
}
