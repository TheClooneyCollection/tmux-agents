//! Read an agent's pending messages and consume acknowledged ones.
use super::{invalid, mailbox, transition};
use crate::{
    atomic,
    lock::locked,
    registry::{self, Map},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use ta_core::{ids::valid_message_id, json::Value};

#[derive(Debug)]
pub struct Message {
    pub id: String,
    pub kind: String,
    pub sender: String,
    pub from_id: String,
    pub queued_at: i64,
    pub text: Option<String>,
}

/// Caller holds the registry lock. A reply consumes the first request from
/// that sender, even if there are several requests in the inbox.
pub fn pending(
    root: &Path,
    agent: &mut Map,
    ack: Option<&str>,
    reply_to: Option<&str>,
    read: bool,
) -> registry::Result<Vec<Message>> {
    let aid = registry::string(agent, "agent_id")?.to_owned();
    let dir = mailbox(&root.join("mailbox"), &aid)?;
    let _lock = locked(&dir.join(".publish.lock"), true)?;
    let mut messages = Vec::new();
    for path in inbox(&dir)? {
        messages.push(message(&path, read)?);
    }
    consume(&dir, &mut messages, ack, reply_to)?;
    let waiting = messages
        .first()
        .map(|m| m.queued_at.to_string())
        .unwrap_or_default();
    if registry::string(agent, "msg_waiting_since").ok() != Some(&waiting) {
        registry::put(agent, "msg_waiting_since", Value::String(waiting));
        atomic::replace(
            &root.join(format!("registry/{aid}.json")),
            registry::dumps(agent).as_bytes(),
            None,
            None,
        )?;
    }
    Ok(messages)
}

/// The new messages, oldest first.
fn inbox(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir.join("new"))? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('m') && name.ends_with(".msg") {
            paths.push((entry.path().metadata()?.modified()?, entry.path()));
        }
    }
    paths.sort_by_key(|(time, _)| *time);
    Ok(paths.into_iter().map(|(_, path)| path).collect())
}

fn message(path: &Path, read: bool) -> io::Result<Message> {
    let raw = fs::read_to_string(path.with_extension("meta"))?;
    let meta: std::collections::HashMap<String, String> = if raw.trim_start().starts_with('{') {
        super::meta_fields(&raw).into_iter().collect()
    } else {
        raw.lines()
            .map(|line| {
                let (k, v) = line
                    .split_once('=')
                    .ok_or_else(|| invalid("invalid metadata"))?;
                Ok((k.to_owned(), v.to_owned()))
            })
            .collect::<io::Result<_>>()?
    };
    let field = |k: &str| {
        meta.get(k)
            .map(|s| s.to_string())
            .ok_or_else(|| invalid("missing metadata"))
    };
    Ok(Message {
        id: path.file_stem().unwrap().to_string_lossy().into_owned(),
        kind: field("kind")?,
        sender: field("from_name")?,
        from_id: field("from_id")?,
        queued_at: field("queued_at")?
            .trim()
            .parse()
            .map_err(|_| invalid("invalid queued_at"))?,
        text: if read {
            Some(fs::read_to_string(path)?)
        } else {
            None
        },
    })
}

/// Acknowledge the given message, or the first request from `reply_to`.
fn consume(
    dir: &Path,
    messages: &mut Vec<Message>,
    ack: Option<&str>,
    reply_to: Option<&str>,
) -> io::Result<()> {
    let ack = match reply_to.filter(|s| !s.is_empty()) {
        Some(sender) => messages
            .iter()
            .find(|m| m.kind == "request" && m.from_id == sender)
            .map(|m| m.id.clone()),
        None => ack.filter(|s| !s.is_empty()).map(str::to_owned),
    };
    if let Some(id) = ack {
        if !valid_message_id(&id) {
            return Err(invalid("invalid message ID"));
        }
        let path = dir.join(format!("new/{id}.msg"));
        if path.exists() {
            transition(&path, "ack-unclaimed", "")?
        } else if !dir.join(format!("cur/{id}.msg")).exists() {
            return Err(invalid("unknown message ID"));
        }
        messages.retain(|m| m.id != id);
    }
    Ok(())
}
