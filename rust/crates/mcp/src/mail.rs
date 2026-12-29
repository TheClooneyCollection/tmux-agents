use crate::{
    identity::{field, unique, Result, ToolError},
    protocol::{object, s, words, Tool},
};
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
use ta_core::{ids, json::Value as V};
use ta_store::{
    mailbox,
    registry::{get, Map},
};

fn terminal(r: &Map) -> bool {
    let address = field(r, "address");
    address.starts_with("tmux:") || address.starts_with("unix:")
}
pub fn linked(a: &Map, b: &Map) -> bool {
    matches!(get(a,"peers"),Some(V::Array(peers)) if peers.contains(&s(field(b,"agent_id"))))
}
pub fn inbox(root: &Path, me: &mut Map, args: &Map) -> Result<V> {
    let ack = get(args, "ack").map(|_| field(args, "ack"));
    if terminal(me) {
        if ack.is_some() {
            return Err(ToolError::refused("terminal delivery owns acknowledgment"));
        }
        return Ok(V::Array(vec![]));
    }
    let messages = mailbox::pending(root, me, ack, None, true)?;
    let item = |m: mailbox::Message| {
        object(&[
            ("id", s(&m.id)),
            ("kind", s(&m.kind)),
            ("sender", s(&m.sender)),
            ("from_id", s(&m.from_id)),
            ("queued_at", V::Number(m.queued_at.to_string())),
            ("text", s(&m.text.unwrap_or_default())),
        ])
    };
    Ok(V::Array(messages.into_iter().map(item).collect()))
}

pub struct Delivery {
    command: Option<Command>,
    id: String,
}
impl Delivery {
    pub fn finish(self, text: &str) -> Result<V> {
        if let Some(mut cmd) = self.command {
            let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::null()).spawn()?;
            let result = child.stdin.take().unwrap().write_all(text.as_bytes());
            let status = child.wait()?;
            if !status.success() {
                return Err(ToolError::refused(&format!(
                    "Command '{cmd:?}' returned non-zero exit status {}.",
                    status.code().unwrap_or(-1)
                )));
            }
            if let Err(e) = result {
                if e.kind() != std::io::ErrorKind::BrokenPipe {
                    return Err(e.into());
                }
            }
        }
        Ok(object(&[("sent", V::Bool(true)), ("id", s(&self.id))]))
    }
}

pub fn send(root: &Path, bin: &Path, me: &mut Map, live: &[Map], args: &Map) -> Result<Delivery> {
    let to = field(args, "to");
    let mailbox = format!("mailbox:{to}");
    let mut dest = unique(
        live.iter()
            .filter(|r| field(r, "name") == to || field(r, "address") == mailbox),
    )?
    .clone();
    if field(args, "from") != field(me, "name") || *me == dest {
        return Err(ToolError::refused("invalid sender or self-send"));
    }
    let target = field(&dest, "address").starts_with("tmux:");
    if !linked(me, &dest) && (target || !linked(&dest, me)) {
        return Err(ToolError::disconnected("not connected"));
    }
    let kind = field(args, "kind");
    let id = ids::new_message_id()?;
    let command = if target && field(me, "address").starts_with("tmux:") {
        let name = field(&dest, "name");
        if name.starts_with('-') {
            return Err(ToolError::refused("ambiguous CLI target"));
        }
        let mut cmd = Command::new("env");
        cmd.arg(format!("TMUX_ASK_MCP_ID={id}"))
            .arg(bin.join("tmux-ask"))
            .args(["--from", field(me, "name")]);
        if kind != "request" {
            cmd.arg(format!("--{kind}"));
        }
        cmd.arg(name);
        Some(cmd)
    } else if target && kind == "note" {
        let mut cmd = Command::new("bash");
        let script = r#"here=$1; . "$1/lib.sh"; . "$1/notes-lib.sh"; notes_write "$2" "$3" "$4" "$5" "$(cat)"; notes_start_digest "$2""#;
        cmd.args(["-ec", script, "mcp"]).arg(bin).args([
            field(&dest, "agent_id"),
            field(me, "agent_id"),
            field(me, "name"),
            &id,
        ]);
        Some(cmd)
    } else {
        publish(root, bin, me, &mut dest, args, &id)?
    };
    if kind == "reply" && !terminal(me) {
        mailbox::pending(root, me, None, Some(field(&dest, "agent_id")), false)?;
    }
    Ok(Delivery { command, id })
}

fn envelope(kind: &str, from: &str, to: &str, id: &str, text: &str) -> String {
    let label = format!("{kind} from {from} to {to}");
    let hint = if kind == "request" {
        format!("\nReply with tmux-ask --reply {from} or MCP send with kind reply.")
    } else {
        String::new()
    };
    format!("[{label} via tmux-ask · {id}]\n{text}{hint}\n[end of {label}]")
}

fn timestamp() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .to_string()
}
fn publish(
    root: &Path,
    bin: &Path,
    me: &Map,
    dest: &mut Map,
    args: &Map,
    id: &str,
) -> Result<Option<Command>> {
    let address = field(dest, "address").to_owned();
    let pane = address.strip_prefix("tmux:");
    let stamp = timestamp();
    let (from, to) = (field(me, "name"), field(dest, "name"));
    let (kind, text) = (field(args, "kind"), field(args, "text"));
    let fields = [
        field(me, "agent_id"),
        field(dest, "agent_id"),
        "",
        from,
        pane.unwrap_or_default(),
        to,
        kind,
        &stamp,
        id,
    ];
    let body = if terminal(dest) {
        envelope(kind, from, to, id, text)
    } else {
        text.into()
    };
    let path = mailbox::publish(&root.join("mailbox"), &fields, body.as_bytes())?;
    if let Some(pane) = pane {
        let mut cmd = Command::new(bin.join("tmux-ask"));
        cmd.args(["--mcp-deliver", pane]).arg(path);
        return Ok(Some(cmd));
    }
    mailbox::pending(root, dest, None, None, false)?;
    if address.starts_with("unix:") {
        if let Err(e) = mailbox::wake(&address) {
            eprintln!("warning: {id} queued, wake failed: {e}")
        }
    }
    Ok(None)
}

fn property(name: &str, key: &str) -> V {
    let mut spec = vec![("type", s("string")), ("minLength", V::Number("1".into()))];
    const LOG: &str = "spawn status report request note progress decision decision-request needs-decision handoff done";
    match key {
        "all" | "keep_unread" | "from_parent" | "landing" => {
            return object(&[("type", s("boolean"))])
        }
        "lines" | "log" => {
            spec = vec![("type", s("integer")), ("minimum", V::Number("0".into()))];
            if key == "lines" {
                spec.push(("maximum", V::Number("20".into())))
            }
        }
        "docs" | "remove_docs" => return object(&[("type", s("array")), ("items", object(&spec))]),
        "kind" => spec.push((
            "enum",
            words(if name == "send" {
                "request reply notice note"
            } else {
                LOG
            }),
        )),
        "status" => spec.push((
            "enum",
            words("design plan-ready active needs-decision ready-to-push done"),
        )),
        "since" => spec.push(("pattern", s("^[0-9]{1,8}[mh]$"))),
        _ => (),
    }
    object(&spec)
}
impl Tool {
    pub fn schema(&self, structured: bool) -> V {
        let Tool(name, desc, required, optional, fields, read) = *self;
        let annotations = object(&[
            ("readOnlyHint", V::Bool(read)),
            ("destructiveHint", V::Bool(false)),
            ("idempotentHint", V::Bool(read)),
        ]);
        let mut schema = vec![
            ("name", s(name)),
            ("description", s(desc)),
            ("annotations", annotations),
        ];
        if structured {
            let props = fields
                .split_whitespace()
                .map(|key| {
                    let ty = match key {
                        "peers" | "messages" | "projects" | "agents" => "array",
                        "sent" => "boolean",
                        _ => "string",
                    };
                    (key.into(), object(&[("type", s(ty))]))
                })
                .collect();
            schema.push((
                "outputSchema",
                object(&[
                    ("type", s("object")),
                    ("properties", V::Object(props)),
                    ("required", words(fields)),
                ]),
            ));
        }
        let props = required
            .split_whitespace()
            .chain(optional.split_whitespace())
            .map(|key| (key.into(), property(name, key)))
            .collect();
        schema.push((
            "inputSchema",
            object(&[
                ("type", s("object")),
                ("properties", V::Object(props)),
                ("required", words(required)),
                ("additionalProperties", V::Bool(false)),
            ]),
        ));
        object(&schema)
    }
    pub fn accepts(&self, args: &Map) -> bool {
        self.2.split_whitespace().all(|k| get(args, k).is_some())
            && args.iter().all(|(k, v)| {
                self.2
                    .split_whitespace()
                    .chain(self.3.split_whitespace())
                    .any(|key| key == k)
                    && valid(v, property(self.0, k))
            })
    }
}
fn valid(value: &V, spec: V) -> bool {
    let V::Object(props) = spec else { return false };
    match (field(&props, "type"), value) {
        ("array", V::Array(items)) => items
            .iter()
            .all(|v| valid(v, get(&props, "items").unwrap().clone())),
        ("integer", V::Number(n)) => n
            .parse::<i64>()
            .is_ok_and(|i| i >= 0 && (get(&props, "maximum").is_none() || i <= 20)),
        ("boolean", V::Bool(_)) => true,
        ("string", V::String(t)) => {
            if t.is_empty() || t.contains('\0') {
                return false;
            }
            if let Some(V::Array(options)) = get(&props, "enum") {
                return options.contains(value);
            }
            if get(&props, "pattern").is_some() {
                return t.strip_suffix(['m', 'h']).is_some_and(|n| {
                    (1..=8).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit())
                });
            }
            true
        }
        _ => false,
    }
}
