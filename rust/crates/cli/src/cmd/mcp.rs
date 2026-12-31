use super::core::registry::Live;
use crate::units::Outcome;
use std::{
    env,
    ffi::OsString,
    io,
    path::Path,
    process::{Command, ExitCode},
};
use ta_core::json::{self, Value as V};
use ta_mcp::{
    identity::{field, Result, Server, ToolError as E},
    protocol::{object, run as output, s},
    tools::catalog,
};
use ta_store::registry::{get, Map};
use ta_tmux::cmd::Tmux;

fn values(v: &V) -> String {
    match v {
        V::String(x) => x.clone(),
        V::Number(x) => x.to_string(),
        V::Array(items) => items.iter().map(values).collect::<Vec<_>>().join(","),
        _ => String::new(),
    }
}

fn mission_args(cmd: &mut Command, action: &str, args: &Map) {
    let first = if action == "add" { "title" } else { "id" };
    for (key, value) in args {
        if key == first || matches!(key.as_str(), "text" | "project") {
            continue;
        }
        let flag = format!("--{}", key.replace('_', "-"));
        match value {
            V::Array(items) => {
                for item in items {
                    cmd.arg(flag.trim_end_matches('s')).arg(values(item));
                }
            }
            V::Bool(false) => (),
            V::Bool(true) => {
                cmd.arg(flag);
            }
            _ => {
                cmd.arg(flag).arg(values(value));
            }
        }
    }
    cmd.arg("--").arg(field(args, first));
    if get(args, "text").is_some() {
        cmd.arg(field(args, "text"));
    }
}

fn summary(action: &str, args: &Map, output: String) -> V {
    let id = field(args, "id");
    let text = match action {
        "add" => return object(&[("id", s(output.trim()))]),
        "set" => {
            let mut result = format!("{id} updated");
            for key in ["status", "owner", "title", "goal", "docs", "remove_docs"] {
                if let Some(value) = get(args, key) {
                    result.push_str(&format!(" {key}={}", values(value)));
                }
            }
            result.trim_end().into()
        }
        "log" => {
            let kind = get(args, "kind").map_or("progress", |_| field(args, "kind"));
            let mut result = format!("{id} logged {kind}");
            if !output.trim().is_empty() {
                result.push_str(&format!(" ({})", output.trim()));
            }
            result
        }
        "done" => format!("{id} status=done"),
        _ => output,
    };
    object(&[("text", s(&text))])
}

// Keep project cwd and socket overrides local to the CLI adapters. Their
// stdout is command data and must never leak onto the JSON-RPC stream.
fn project(server: &Server<Live>, method: &str, args: &Map, me: Option<&Map>) -> Result<V> {
    let mut cwd = field(args, "project");
    if cwd.is_empty() {
        cwd = me
            .filter(|m| field(m, "address").starts_with("tmux:"))
            .map_or("", |m| field(m, "cwd"));
    }
    if !Path::new(cwd).is_dir() {
        return Err(E::invalid("project directory required"));
    }
    if method == "board" {
        let mut cmd = ta_core::exe::command_in(server.stubs.as_deref(), "tmux-agents-board");
        cmd.current_dir(cwd).arg("--json");
        if get(args, "all") == Some(&V::Bool(true)) {
            cmd.arg("--all");
        }
        return json::parse(&output(&mut cmd)?).ok_or_else(|| E::refused("invalid board JSON"));
    }
    let action = method.strip_prefix("mission_").unwrap_or("show");
    let mut cmd = ta_core::exe::command_in(server.stubs.as_deref(), "tmux-agents-mission");
    cmd.current_dir(cwd).args([
        action,
        "--from",
        me.map_or("anonymous", |m| field(m, "name")),
    ]);
    mission_args(&mut cmd, action, args);
    if env::var_os("TMUX").is_none_or(|t| t.is_empty()) {
        if action == "send" {
            return Err(E::refused("mission send requires a tmux socket"));
        }
        let mut socket = server.root.join("no-socket").into_os_string();
        socket.push(",0,0");
        cmd.env("TMUX", socket);
    }
    Ok(summary(action, args, output(&mut cmd)?))
}

fn ask(server: &mut Server<Live>, target: &str, kind: &str, text: &[u8]) -> Result<()> {
    let V::Object(me) = server.base_call("whoami", &Map::new())? else {
        unreachable!()
    };
    let sender = if server.cli_sender.is_empty() {
        field(&me, "name")
    } else {
        &server.cli_sender
    };
    let text = std::str::from_utf8(text)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let args = Map::from_iter([
        ("from".into(), s(sender)),
        ("to".into(), s(target)),
        ("kind".into(), s(kind)),
        ("text".into(), V::String(text)),
    ]);
    if !catalog()
        .iter()
        .any(|tool| tool.0 == "send" && tool.accepts(&args))
    {
        return Err(E::invalid("invalid tool arguments"));
    }
    let V::Object(result) = server.base_call("send", &args)? else {
        unreachable!()
    };
    println!("sent {}", field(&result, "id"));
    Ok(())
}

fn server(sender: &str) -> Server<Live> {
    Server::new(Live(Some(Tmux::from_env_or_plain())), sender.into())
}

/// `mcp --screen MODE SENDER PEER COUNT` in process, as `pane` when given:
/// what it prints and its status. Failures go to stderr.
pub(crate) fn screen(args: [&str; 4], pane: Option<&str>) -> (Vec<u8>, u8) {
    let [mode, sender, peer, count] = args;
    let mut server = server(sender);
    if let Some(pane) = pane {
        server.pane = Some(pane.into());
    }
    match server.screen(mode, peer, count) {
        Ok(lines) => (
            lines
                .iter()
                .flat_map(|l| [l.as_bytes(), b"\n"])
                .flatten()
                .copied()
                .collect(),
            0,
        ),
        Err(e) => {
            let _ = finish("screen", Err(e));
            (Vec::new(), 1)
        }
    }
}

/// `mcp --ask FROM TARGET KIND` in process, `text` standing for its stdin.
pub(crate) fn send(from: &str, target: &str, kind: &str, text: &[u8]) -> ExitCode {
    finish("tmux-ask", ask(&mut server(from), target, kind, text))
}

fn finish(prefix: &str, result: Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(E(V::Object(detail))) => {
            eprintln!("{prefix}: {}", field(&detail, "message"));
            ExitCode::FAILURE
        }
        Err(_) => ExitCode::FAILURE,
    }
}

pub fn command() -> clap::Command {
    let mode = |name: &'static str, values: &'static [&'static str]| {
        clap::Arg::new(name)
            .long(name)
            .num_args(values.len())
            .value_names(values)
            .allow_hyphen_values(true)
            .value_parser(clap::value_parser!(OsString))
            .hide(true)
    };
    clap::Command::new("mcp")
        .about("Serve MCP (JSON-RPC) over stdio (experimental)")
        .after_help(super::run::EXPERIMENTAL)
        .arg(mode("screen", &["OP", "SENDER", "PEER", "LINES"]))
        .arg(mode("ask", &["SENDER", "TARGET", "KIND"]).conflicts_with("screen"))
}

pub fn run(args: &[OsString]) -> Outcome {
    let m = match super::arguments::parse(command().bin_name("tmux-agents mcp"), args) {
        Ok(m) => m,
        Err(code) => return Some(super::arguments::usage_status(code)),
    };
    let values = |key: &str| -> Option<Vec<String>> {
        let v = m.get_many::<OsString>(key)?;
        Some(v.map(|a| a.to_string_lossy().into_owned()).collect())
    };
    Some(match (values("screen"), values("ask")) {
        (Some(v), _) => {
            let (out, code) = screen([&v[0], &v[1], &v[2], &v[3]], None);
            let _ = io::Write::write_all(&mut io::stdout(), &out);
            ExitCode::from(code)
        }
        (_, Some(v)) => match io::read_to_string(io::stdin()) {
            Ok(text) => send(&v[0], &v[1], &v[2], text.as_bytes()),
            Err(e) => finish("tmux-ask", Err(e.into())),
        },
        _ => match server("").serve(&catalog(), |srv, name, args| srv.call(name, args, project)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use ta_core::json::dumps;
    use ta_mcp::protocol::base_tools;
    use ta_store::registry::Map;

    fn respond(server: &mut Server<Live>, input: &str) -> Option<String> {
        server
            .response(input.as_bytes(), &base_tools(), Server::base_call)
            .map(|v| dumps(&v))
    }

    #[test]
    fn integer_args_are_passed_as_decimal_text() {
        let args = Map::from_iter([
            ("id".into(), s("M1")),
            ("text".into(), s("note")),
            ("log".into(), V::from(-3)),
        ]);
        let mut cmd = Command::new("x");
        mission_args(&mut cmd, "show", &args);
        let argv: Vec<_> = cmd.get_args().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(argv, ["--log", "-3", "--", "M1", "note"]);
    }

    #[test]
    fn protocol_and_input_errors() {
        let mut server = Server::new(Live(None), String::new());
        assert!(respond(&mut server, r#"{"jsonrpc":"2.0","method":"ping"}"#).is_none());
        for (input, code) in [
            ("{", "-32700"),
            (r#"{"jsonrpc":"2.0","method":"ping","id":false}"#, "-32600"),
            (
                r#"{"jsonrpc":"2.0","method":"ping","id":1,"params":[]}"#,
                "-32602",
            ),
            (r#"{"jsonrpc":"2.0","method":"bad","id":1}"#, "-32601"),
            (
                r#"{"jsonrpc":"2.0","method":"tools/call","id":1,"params":{"name":"send"}}"#,
                "invalid_arguments",
            ),
        ] {
            assert!(respond(&mut server, input).unwrap().contains(code));
        }
    }

    #[test]
    fn negotiate_output_schema() {
        let mut server = Server::new(Live(None), String::new());
        let list = r#"{"jsonrpc":"2.0","method":"tools/list","id":"a"}"#;
        assert!(respond(&mut server, list).unwrap().contains("outputSchema"));
        respond(
            &mut server,
            r#"{"jsonrpc":"2.0","method":"initialize","id":1,"params":{"protocolVersion":"2024-11-05"}}"#,
        );
        assert!(!respond(&mut server, list).unwrap().contains("outputSchema"));
    }

    #[test]
    fn binding_survives_name_reuse() {
        let mut server = Server::new(Live(None), String::new());
        server.pane = Some("%1".into());
        server.name = Some("main".into());
        let mut me = Map::from_iter([
            ("agent_id".into(), s("a000000000001")),
            ("name".into(), s("main")),
            ("address".into(), s("tmux:%1")),
        ]);
        assert_eq!(
            server.resolve(&[me.clone()], false).unwrap(),
            Some(me.clone())
        );
        me.insert("agent_id".into(), s("a000000000002"));
        assert!(server.resolve(&[me], false).is_err());
    }

    #[test]
    fn inbox_structured_content_wraps_the_array() {
        let mut server = Server::new(Live(None), String::new());
        let msg = br#"{"jsonrpc":"2.0","method":"tools/call","id":1,"params":{"name":"inbox"}}"#;
        let reply = server
            .response(msg, &base_tools(), |_, _, _| {
                Ok(ta_core::json::Value::Array(vec![]))
            })
            .unwrap();
        assert!(dumps(&reply).contains(r#""structuredContent":{"messages":[]}"#));
    }
}
