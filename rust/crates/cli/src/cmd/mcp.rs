use super::core::registry::Live;
use crate::{fallback::bin_dir, units::Outcome};
use std::{ffi::OsString, process::ExitCode};
use ta_mcp::{identity::Server, protocol::base_tools};
use ta_tmux::cmd::Tmux;

pub fn run(args: &[OsString]) -> Outcome {
    match args {
        [] => {
            let tools = base_tools();
            // Until the extended catalog is available, proxy the entire session
            // before reading stdin. A client can call any advertised tool at any time.
            if !tools.iter().any(|tool| tool.0 == "mission_send") {
                return None;
            }
            let mut server = Server::new(Live(Tmux::from_env().ok()), bin_dir(), String::new());
            Some(match server.serve(&tools, Server::base_call) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::FAILURE
                }
            })
        }
        [mode, _, _, _, _] if mode == "--screen" => None,
        [mode, _, _, _] if mode == "--ask" => None,
        _ => {
            eprintln!("usage: tmux-agents mcp (JSON-RPC over stdio)");
            eprintln!("Experimental: tested with stub agents; behaviour may change.");
            Some(if args == ["--help"] {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ta_core::json::{dumps, Style};
    use ta_mcp::protocol::s;
    use ta_store::registry::Map;

    fn respond(server: &mut Server<Live>, input: &str) -> Option<String> {
        server
            .response(input.as_bytes(), &base_tools(), Server::base_call)
            .map(|v| dumps(&v, Style::Default))
    }

    #[test]
    fn protocol_and_input_errors() {
        let mut server = Server::new(Live(None), bin_dir(), String::new());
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
        let mut server = Server::new(Live(None), bin_dir(), String::new());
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
        let mut server = Server::new(Live(None), bin_dir(), String::new());
        server.pane = Some("%1".into());
        server.name = Some("main".into());
        let mut me = Map::from([
            ("agent_id".into(), s("a000000000001")),
            ("name".into(), s("main")),
            ("address".into(), s("tmux:%1")),
        ]);
        assert_eq!(
            server.resolve(&[me.clone()], false).unwrap(),
            Some(me.clone())
        );
        me[0].1 = s("a000000000002");
        assert!(server.resolve(&[me], false).is_err());
    }

    #[test]
    fn inbox_structured_content_wraps_the_array() {
        let mut server = Server::new(Live(None), bin_dir(), String::new());
        let msg = br#"{"jsonrpc":"2.0","method":"tools/call","id":1,"params":{"name":"inbox"}}"#;
        let reply = server
            .response(msg, &base_tools(), |_, _, _| {
                Ok(ta_core::json::Value::Array(vec![]))
            })
            .unwrap();
        assert!(dumps(&reply, Style::Default).contains(r#""structuredContent": {"messages": []}"#));
    }
}
