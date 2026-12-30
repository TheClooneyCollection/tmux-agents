use crate::identity::{field, Result, Server, ToolError};
use std::{
    io::{self, BufRead, Write},
    process::{Command, Stdio},
};
use ta_core::json::{self, Style, Value as V};
use ta_store::registry as reg;
use ta_store::registry::{get, Map, Panes};

pub fn s(t: &str) -> V {
    V::String(t.to_owned())
}
pub fn object(fields: &[(&str, V)]) -> V {
    V::Object(
        fields
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
    )
}

pub fn run(cmd: &mut Command) -> Result<String> {
    let out = cmd.stdin(Stdio::null()).output()?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout)
            .replace("\r\n", "\n")
            .replace('\r', "\n"));
    }
    Err(classify(&String::from_utf8_lossy(&out.stderr)))
}

/// Maps a helper's stderr to a tool error the way Python's run() did.
pub fn classify(stderr: &str) -> ToolError {
    let msg = match stderr.trim() {
        "" => "command failed",
        m => m,
    };
    let has = |words: &[&str]| words.iter().any(|w| msg.contains(w));
    if has(&["unknown mission ID", "document file not found"]) {
        ToolError::new("not_found", msg, "Check the project and mission ID.")
    } else if has(&[
        "lock timeout",
        "locked after retries",
        "already in progress",
    ]) {
        ToolError::busy(msg)
    } else if msg.contains("not connected") {
        ToolError::disconnected(msg)
    } else if has(&[
        "invalid ",
        "cannot be combined",
        "requires ",
        "must ",
        "needs ",
    ]) {
        ToolError::invalid(msg)
    } else {
        ToolError::refused(msg)
    }
}

/// `git describe` in the checkout this binary was built from, else the
/// newest CHANGELOG version built in.
pub fn version_string() -> String {
    if let Ok(v) = run(Command::new("git")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["describe", "--tags", "--match", "v[0-9]*"]))
    {
        return v.trim().trim_start_matches('v').into();
    }
    let log = include_str!("../../../../CHANGELOG.md");
    for line in log.lines().filter_map(|l| l.strip_prefix("## v")) {
        let v: String = line
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        if !v.is_empty() {
            return v;
        }
    }
    "unknown".into()
}

fn error(id: V, code: i32, message: &str) -> V {
    let detail = object(&[
        ("code", V::Number(code.to_string())),
        ("message", s(message)),
    ]);
    object(&[("jsonrpc", s("2.0")), ("id", id), ("error", detail)])
}
fn content(name: &str, outcome: Result<V>, structured: bool) -> V {
    let failed = outcome.is_err();
    let value = outcome.unwrap_or_else(|e| e.0);
    let text = json::dumps(&value, Style::Default);
    let item = object(&[("type", s("text")), ("text", s(&text))]);
    let mut result = vec![
        ("content", V::Array(vec![item])),
        ("isError", V::Bool(failed)),
    ];
    if structured && !failed {
        result.push((
            "structuredContent",
            if name == "inbox" {
                object(&[("messages", value)])
            } else {
                value
            },
        ));
    }
    object(&result)
}
fn arguments_map<'a>(msg: &'a Map, key: &str, empty: &'a Map) -> Option<&'a Map> {
    match get(msg, key) {
        None => Some(empty),
        Some(V::Object(m)) => Some(m),
        _ => None,
    }
}

pub type Call<P> = fn(&mut Server<P>, &str, &Map) -> Result<V>;
impl<P: Panes> Server<P> {
    fn initialize(&mut self, params: &Map) -> V {
        let versions = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
        let requested = field(params, "protocolVersion");
        let version = if versions.contains(&requested) {
            requested
        } else {
            versions[0]
        };
        self.structured = version >= "2025-06-18";
        let info = object(&[
            ("name", s("tmux-agents")),
            ("version", s(&version_string())),
        ]);
        object(&[
            ("protocolVersion", s(version)),
            ("capabilities", object(&[("tools", object(&[]))])),
            ("serverInfo", info),
        ])
    }

    fn invoke(&mut self, params: &Map, tools: &[Tool], call: Call<P>) -> Option<V> {
        let name = field(params, "name");
        let tool = tools.iter().find(|t| t.0 == name)?;
        let empty = Map::new();
        let args = arguments_map(params, "arguments", &empty)?;
        let outcome = if name == "mission_send" && !self.dispatch {
            Err(ToolError::new(
                "refused",
                "dispatch disabled",
                "Start with TMUX_AGENTS_MCP_DISPATCH=1.",
            ))
        } else if !tool.accepts(args) {
            Err(ToolError::invalid("invalid tool arguments"))
        } else {
            call(self, name, args)
        };
        Some(content(name, outcome, self.structured))
    }

    pub fn response(&mut self, input: &[u8], tools: &[Tool], call: Call<P>) -> Option<V> {
        let Some(msg) = std::str::from_utf8(input).ok().and_then(json::parse) else {
            return Some(error(V::Null, -32700, "Parse error"));
        };
        let invalid = || Some(error(V::Null, -32600, "Invalid Request"));
        let V::Object(msg) = msg else {
            return invalid();
        };
        let Some(V::String(method)) = get(&msg, "method") else {
            return invalid();
        };
        if field(&msg, "jsonrpc") != "2.0" {
            return invalid();
        }
        let id = match get(&msg, "id")? {
            V::String(t) => s(t),
            V::Number(n) if !n.contains(['.', 'e', 'E']) => {
                V::Number(if n == "-0" { "0".into() } else { n.clone() })
            }
            _ => return invalid(),
        };
        let empty = Map::new();
        let Some(params) = arguments_map(&msg, "params", &empty) else {
            return Some(error(id, -32602, "Invalid params"));
        };
        let result = match method.as_str() {
            "initialize" => self.initialize(params),
            "ping" => object(&[]),
            "tools/list" => {
                let items = tools
                    .iter()
                    .filter(|t| self.dispatch || t.0 != "mission_send")
                    .map(|t| t.schema(self.structured))
                    .collect();
                object(&[("tools", V::Array(items))])
            }
            "tools/call" => match self.invoke(params, tools, call) {
                Some(v) => v,
                None => return Some(error(id, -32602, "Invalid tool or arguments")),
            },
            _ => return Some(error(id, -32601, "Method not found")),
        };
        Some(object(&[
            ("jsonrpc", s("2.0")),
            ("id", id),
            ("result", result),
        ]))
    }

    pub fn serve(&mut self, tools: &[Tool], call: Call<P>) -> io::Result<()> {
        // SAFETY: the single-threaded stdio server owns this process until exit.
        unsafe {
            libc::umask(0o077);
        }
        let mut output = io::stdout().lock();
        for line in io::stdin().lock().split(b'\n') {
            if let Some(reply) = self.response(&line?, tools, call) {
                writeln!(output, "{}", json::dumps(&reply, Style::Default))?;
                output.flush()?;
            }
        }
        Ok(())
    }
}

impl From<io::Error> for ToolError {
    fn from(e: io::Error) -> Self {
        if e.kind() == io::ErrorKind::TimedOut {
            Self::busy(&e.to_string())
        } else {
            Self::refused(&e.to_string())
        }
    }
}
impl From<reg::Error> for ToolError {
    fn from(e: reg::Error) -> Self {
        match e {
            reg::Error::Io(e) => e.into(),
            reg::Error::Tmux(m) => Self::refused(&m),
            reg::Error::Decline => Self::refused("invalid registry record"),
        }
    }
}

pub fn base_tools() -> Vec<Tool> {
    let identity = "agent_id name address peers";
    vec![
        Tool(
            "whoami",
            "Identify the live agent bound to this server.",
            "",
            "",
            identity,
            true,
        ),
        Tool(
            "register",
            "Claim a free name outside an existing agent.",
            "name",
            "",
            identity,
            false,
        ),
        Tool(
            "send",
            "Send text from your exact name to a connected peer.",
            "from to kind text",
            "",
            "sent id",
            false,
        ),
        Tool(
            "inbox",
            "List pending mail. Pass ack with a message ID to acknowledge it.",
            "",
            "ack",
            "messages",
            false,
        ),
    ]
}

pub struct Tool(
    pub &'static str,
    pub &'static str,
    pub &'static str,
    pub &'static str,
    pub &'static str,
    pub bool,
);
pub(crate) fn words(list: &str) -> V {
    V::Array(list.split_whitespace().map(s).collect())
}
