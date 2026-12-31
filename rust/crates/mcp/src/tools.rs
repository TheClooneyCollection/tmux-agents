use crate::{
    identity::{field, unique, Result, Server, ToolError as E},
    mail::linked,
    protocol::{base_tools, classify, object, s, Tool},
};
use std::{
    env, fs,
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::Path,
    process::Command,
    time::Duration,
};
use ta_core::{ids, json::Value as V};
use ta_store::{
    lock, mailbox, notes,
    paths::Paths,
    registry::{self as reg, get, Map, Panes, Probe},
};

pub fn catalog() -> Vec<Tool> {
    macro_rules! project {
        ($name:literal, $desc:literal, $req:literal, $opt:literal, $out:literal, $read:literal) => {
            Tool(
                $name,
                concat!(
                    $desc,
                    " Project is a directory path, defaulting to the bound pane directory."
                ),
                $req,
                $opt,
                $out,
                $read,
            )
        };
    }
    let mut tools = base_tools();
    macro_rules! extend {
        ($($item:expr),* $(,)?) => { tools.extend([$($item),*]); };
    }
    extend! {
        project!("board", "Read the mission board.", "", "project all", "view projects", true),
        project!("mission", "Show a mission and recent log.", "id", "project log", "text", true),
        Tool("agent_status", "Read agent states. Positive lines preview self or a connected peer.", "", "name lines", "agents", true),
        Tool("notes", "Read quiet notes and mark read unless keep_unread.", "", "since keep_unread", "text", false),
        project!("mission_add", "Create a mission.", "title", "project goal owner status docs", "id", false),
        project!("mission_set", "Edit a mission.", "id", "project status owner title goal docs remove_docs", "text", false),
        project!("mission_log", "Append a log entry.", "id text", "project kind", "text", false),
        project!("mission_done", "Complete a mission.", "id text", "project", "text", false),
        project!("mission_send", "Dispatch work to an interface.", "id text", "project base from_parent landing", "text", false),
    }
    tools
}

impl<P: Panes> Server<P> {
    fn live(&mut self) -> Result<Vec<Map>> {
        let dir = self.root.join("registry");
        let _guard = lock::locked(&dir.join(".lock"), true)?;
        let panes = self.snapshot()?;
        Ok(reg::registrations(&dir, &panes, &Probe::system())?)
    }

    pub fn call(
        &mut self,
        method: &str,
        args: &Map,
        project: impl FnOnce(&Self, &str, &Map, Option<&Map>) -> Result<V>,
    ) -> Result<V> {
        if matches!(method, "whoami" | "register" | "send" | "inbox") {
            return self.base_call(method, args);
        }
        let lines = match get(args, "lines") {
            Some(V::Number(n)) => n.as_i64().unwrap_or_default(),
            _ => 0,
        };
        let live = self.live()?;
        let anon = matches!(method, "board" | "mission" | "agent_status") && lines == 0;
        let me = self.resolve(&live, anon)?;
        match method {
            "agent_status" => status(&self.root, me.as_ref(), &live, field(args, "name"), lines),
            "notes" => read_notes(&notes_paths(), field(&me.unwrap(), "agent_id"), args),
            _ => project(self, method, args, me.as_ref()),
        }
    }

    /// The lines `--screen MODE SENDER PEER COUNT` prints.
    pub fn screen(&mut self, mode: &str, peer: &str, count: &str) -> Result<Vec<String>> {
        let V::Object(who) = self.base_call("whoami", &Map::new())? else {
            unreachable!()
        };
        if !self.cli_sender.is_empty()
            && self.cli_sender != field(&who, "name")
            && Some(&self.cli_sender) != self.pane.as_ref()
        {
            return Err(E::refused("invalid sender"));
        }
        let live = self.live()?;
        let me = unique(
            live.iter()
                .filter(|r| field(r, "agent_id") == field(&who, "agent_id")),
        )?;
        let name = if peer.is_empty() {
            field(me, "name")
        } else {
            peer
        };
        let target = unique(live.iter().filter(|r| field(r, "name") == name))?;
        if !connected(me, target) {
            return Err(E::refused("not connected. Set TMUX_AGENTS_MCP_PEERS to the live peer name before starting the wrapper."));
        }
        let mut out = Vec::new();
        if mode == "status" {
            let label = if peer.is_empty() { "you" } else { "peer" };
            out.push(format!(
                "{label}: {name} kind={} state={}",
                field(target, "kind"),
                field(target, "state")
            ));
        }
        let lines = count.trim().parse().map_err(|_| {
            E::refused(&format!(
                "invalid literal for int() with base 10: '{count}'"
            ))
        })?;
        out.extend(preview(target, mode, lines)?);
        Ok(out)
    }
}

fn connected(me: &Map, target: &Map) -> bool {
    me == target || linked(me, target) || linked(target, me)
}

fn notes_paths() -> Paths {
    Paths::new(
        env::var_os("HOME").unwrap_or_default().into(),
        env::var_os("XDG_STATE_HOME"),
        env::var_os("TMUX")
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "direct".into()),
    )
}

fn read_notes(paths: &Paths, id: &str, args: &Map) -> Result<V> {
    let since = field(args, "since");
    let after = if since.is_empty() {
        0
    } else {
        let scale = if since.ends_with('h') { 3600 } else { 60 };
        notes::now() as i64 - since[..since.len() - 1].parse::<i64>().unwrap() * scale
    };
    let error = |e: notes::Error| classify(e.message().unwrap_or(""));
    let dir = notes::prepare(paths, id).map_err(error)?;
    let mut inbox = notes::Inbox::open(dir).map_err(error)?;
    let selected = inbox.select(&after.to_string(), false);
    let text = notes::listing(&selected)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    if get(args, "keep_unread") != Some(&V::Bool(true)) {
        if let Some(last) = selected.last() {
            inbox.advance(&notes::perl_num(last.id)).map_err(error)?;
        }
    }
    Ok(object(&[("text", s(&text))]))
}

fn pane_kind(root: &Path, r: &Map) -> Result<String> {
    let id = field(r, "agent_id");
    if ids::valid_agent_id(id) {
        match fs::read(root.join("sessions").join(id)) {
            Ok(data) => {
                if let Some(kind) = record_kind(&data) {
                    return Ok(kind);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(match field(r, "name").split('-').next() {
        Some(prefix @ ("claude" | "codex")) => prefix,
        _ => field(r, "kind"),
    }
    .into())
}

fn status(root: &Path, me: Option<&Map>, live: &[Map], name: &str, lines: i64) -> Result<V> {
    let name = if name.is_empty() {
        me.map_or("", |m| field(m, "name"))
    } else {
        name
    };
    let targets = if name.is_empty() {
        live
    } else {
        std::slice::from_ref(unique(live.iter().filter(|r| field(r, "name") == name))?)
    };
    let mut agents = vec![];
    for target in targets {
        let mut row = Map::new();
        for key in [
            "name",
            "kind",
            "state",
            "state_since",
            "role",
            "mission",
            "msg_waiting_since",
        ] {
            row.insert(
                key.into(),
                get(target, key).cloned().unwrap_or_else(|| s("")),
            );
        }
        if field(target, "address").starts_with("tmux:") {
            reg::put(&mut row, "kind", s(&pane_kind(root, target)?));
        }
        if lines != 0 {
            if !me.is_some_and(|m| connected(m, target)) {
                return Err(E::disconnected("not connected"));
            }
            let rows = preview(target, "peek", lines)?
                .into_iter()
                .map(V::String)
                .collect();
            row.insert("screen".into(), V::Array(rows));
        }
        agents.push(V::Object(row));
    }
    Ok(object(&[("agents", V::Array(agents))]))
}

fn capture(addr: &str, peek: bool) -> Result<Vec<u8>> {
    if let Some(pane) = addr.strip_prefix("tmux:") {
        let mut cmd = Command::new("tmux");
        cmd.args(["capture-pane", "-pt", pane]);
        if peek {
            cmd.args(["-J", "-S", "-500"]);
        }
        let out = cmd.stderr(std::process::Stdio::inherit()).output()?;
        if !out.status.success() {
            let args = cmd
                .get_args()
                .map(|v| format!("'{}'", v.to_string_lossy()))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(E::refused(&format!(
                "Command '['tmux', {args}]' returned non-zero exit status {}.",
                out.status.code().unwrap_or(1)
            )));
        }
        return Ok(out.stdout);
    }
    let path = addr
        .strip_prefix("unix:")
        .ok_or_else(|| E::refused("no terminal screen"))?;
    let mut client = UnixStream::connect(path)?;
    let timeout = Some(Duration::from_secs(4));
    client.set_read_timeout(timeout)?;
    client.set_write_timeout(timeout)?;
    if !mailbox::same_user(&client)? {
        return Err(E::refused("wrong socket owner"));
    }
    client.write_all(if peek { b"P" } else { b"S" })?;
    let mut data = vec![];
    client.read_to_end(&mut data).map_err(|e| match e.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => E::busy("timed out"),
        _ => e.into(),
    })?;
    Ok(data)
}

fn preview(target: &Map, mode: &str, lines: i64) -> Result<Vec<String>> {
    let data = capture(field(target, "address"), mode == "peek")?;
    if data.is_empty() {
        return Err(E::refused("snapshot unavailable"));
    }
    let text = String::from_utf8(data).map_err(|e| E::refused(&e.to_string()))?;
    let mut rows: Vec<_> = text.split('\n').collect();
    while rows.last().is_some_and(|r| {
        r.chars()
            .all(|c| c.is_whitespace() || matches!(c, '\u{2800}' | '\u{200b}'))
    }) {
        rows.pop();
    }
    let start = if lines < 0 {
        lines.unsigned_abs() as usize
    } else {
        rows.len().saturating_sub(lines as usize)
    };
    Ok(rows.into_iter().skip(start).map(str::to_owned).collect())
}

/// The last non-empty `kind=` of a session record, or its JSON `kind`.
fn record_kind(data: &[u8]) -> Option<String> {
    if let Some(fields) = ta_core::kv::json_fields(data) {
        let kind = fields.into_iter().find(|(k, _)| k == b"kind")?.1;
        return Some(String::from_utf8_lossy(&kind).into_owned()).filter(|v| !v.is_empty());
    }
    String::from_utf8_lossy(data)
        .lines()
        .rev()
        .filter_map(|l| l.strip_prefix("kind="))
        .find(|v| !v.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapper_preview_requests_and_trims_rows() {
        use std::os::unix::net::UnixListener;
        let path = env::temp_dir().join(ids::random_hex12().unwrap());
        let listener = UnixListener::bind(&path).unwrap();
        let target = Map::from_iter([("address".into(), s(&format!("unix:{}", path.display())))]);
        let wrapper = std::thread::spawn(move || {
            for op in b"PS" {
                let mut conn = listener.accept().unwrap().0;
                let mut buf = [0];
                conn.read_exact(&mut buf).unwrap();
                assert_eq!(buf[0], *op);
                conn.write_all("first\nlast\n \u{2800}\u{200b}\n".as_bytes())
                    .unwrap();
            }
        });
        assert_eq!(preview(&target, "peek", 1).unwrap(), ["last"]);
        assert_eq!(preview(&target, "status", 3).unwrap(), ["first", "last"]);
        wrapper.join().unwrap();
        fs::remove_file(path).unwrap();
    }

    fn notes_home() -> (Paths, std::path::PathBuf) {
        let home = env::temp_dir().join(ids::random_hex12().unwrap());
        let paths = Paths::new(home.clone(), None, "direct".into());
        (paths, home)
    }

    #[test]
    fn notes_text_translates_carriage_returns_like_python() {
        let id = &format!("a{}", ids::random_hex12().unwrap());
        let (paths, home) = notes_home();
        let note = notes::NewNote {
            from_id: id,
            from_name: "sender",
            message_id: "m1",
            at: None,
            text: "one\r\ntwo\rthree",
        };
        notes::write(&paths, id, &note).unwrap();
        let args = Map::from_iter([("keep_unread".into(), V::Bool(true))]);
        let V::Object(out) = read_notes(&paths, id, &args).unwrap() else {
            panic!()
        };
        let text = field(&out, "text");
        assert!(text.contains("one\ntwo\nthree"), "{text:?}");
        assert!(!text.contains('\r'));
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn notes_helper_errors_use_the_shared_classifier() {
        let id = &format!("a{}", ids::random_hex12().unwrap());
        let (paths, home) = notes_home();
        let dir = notes::prepare(&paths, id).unwrap();
        fs::write(dir.join(".cursor"), "x\n").unwrap();
        let E(V::Object(err)) = read_notes(&paths, id, &Map::new()).unwrap_err() else {
            panic!()
        };
        assert_eq!(field(&err, "code"), "invalid_arguments");
        assert_eq!(field(&err, "message"), "invalid notes counter");
        let _ = fs::remove_dir_all(home);
    }
}
