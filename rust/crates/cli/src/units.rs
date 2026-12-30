use crate::cmd;
use std::{ffi::OsString, process::ExitCode};
use Legacy::*;

/// None declines this invocation. Both success and failure are final when handled.
pub type Outcome = Option<ExitCode>;
pub enum Legacy {
    Script(&'static str),
    Python(&'static str),
    Awk,
    Work,
    Internal,
}
pub struct Unit {
    pub name: &'static str,
    pub run: fn(&[OsString]) -> Outcome,
    pub legacy: Legacy,
}

macro_rules! units {
    ($($name:literal => $module:ident, $legacy:expr;)*) => {
        pub const UNITS: &[Unit] = &[$(Unit {
            name: $name,
            run: cmd::$module::run,
            legacy: $legacy,
        }),*];
    };
}

units! {
    "core" => core, Python("tmux_agents_core.py");
    "mission" => mission, Python("tmux_agents_mission.py");
    "config" => config, Python("tmux_agents_config.py");
    "board" => board, Python("tmux_agents_board.py");
    "list" => list, Python("tmux_agents_list.py");
    "render" => render, Awk;
    "ask-parse" => ask_parse, Python("tmux_agents_ask.py");
    "work" => work, Work;
    "mcp" => mcp, Python("tmux-agents-mcp");
    "run" => run, Python("tmux-agents-run");
    "attach" => attach, Python("tmux-agents-attach");
    "board-serve" => board_serve, Python("tmux-agents-board-serve.py");
    "read" => read, Script("tmux-read");
    "peek" => peek, Script("tmux-peek");
    "peers" => peers, Script("tmux-peers");
    "rename" => rename, Script("tmux-rename");
    "disconnect" => disconnect, Script("tmux-disconnect");
    "role" => role, Script("tmux-agents-role");
    "connect" => connect, Script("tmux-connect");
    "dismiss" => dismiss, Script("tmux-dismiss");
    "open" => open, Script("tmux-agents-open");
    "notes" => notes, Script("tmux-notes");
    "notes-digest" => notes_digest, Script("tmux-agents-notes-digest.sh");
    "report" => report, Script("tmux-agent-report");
    "ask" => ask, Script("tmux-ask");
    "spawn" => spawn, Script("tmux-spawn");
    "start" => start, Script("tmux-agents-start");
    "startup" => startup, Script("tmux-agents-startup.sh");
    "status" => status, Script("tmux-agents-status");
    "ci" => ci, Script("tmux-agents-ci");
    "shell" => shell, Script("tmux-shell");
    "shell-run" => shell_run, Script("tmux-shell-run");
    "shell-history" => shell_history, Script("tmux-shell-history");
    "chain" => chain, Script("tmux-agents-chain");
    "chain-config" => chain_config, Script("tmux-agents-chain-config");
    "chain-profile" => chain_profile, Script("tmux-agents-chain-profile");
    "main-sequence" => main_sequence, Script("tmux-agents-main-sequence");
    "project-sync" => project_sync, Script("tmux-agents-project-sync");
    "board-ui" => board_ui, Script("tmux-agents-board");
    "agents" => agents, Script("tmux-agents");
    "list-build" => list_build, Internal;
    "term-replay" => term_replay, Internal;
    "fixture" => fixture, Internal;
}

/// One installed command name: the unit it runs and the arguments its
/// script put first. Rows are append-only, like the units above.
pub struct Link {
    pub name: &'static str,
    pub unit: &'static str,
    pub prefix: &'static [&'static str],
}

macro_rules! links {
    ($($name:literal => $unit:literal $([$($arg:literal),*])?;)*) => {
        pub const LINKS: &[Link] = &[$(Link {
            name: $name,
            unit: $unit,
            prefix: &[$($($arg),*)?],
        }),*];
    };
}

links! {
    "tmux-agents" => "agents";
    "tmux-agent-report" => "report";
    "tmux-agents-attach" => "attach";
    "tmux-agents-board" => "board-ui";
    "tmux-agents-chain" => "chain";
    "tmux-agents-chain-config" => "chain-config";
    "tmux-agents-chain-profile" => "chain-profile";
    "tmux-agents-ci" => "ci";
    "tmux-agents-main-sequence" => "main-sequence";
    "tmux-agents-mcp" => "mcp";
    "tmux-agents-mission" => "mission" ["run"];
    "tmux-agents-notes-digest.sh" => "notes-digest";
    "tmux-agents-open" => "open";
    "tmux-agents-project-config" => "config" ["project"];
    "tmux-agents-project-sync" => "project-sync";
    "tmux-agents-role" => "role";
    "tmux-agents-run" => "run";
    "tmux-agents-start" => "start";
    "tmux-agents-startup.sh" => "startup";
    "tmux-agents-status" => "status";
    "tmux-ask" => "ask";
    "tmux-connect" => "connect";
    "tmux-disconnect" => "disconnect";
    "tmux-dismiss" => "dismiss";
    "tmux-notes" => "notes";
    "tmux-peek" => "peek";
    "tmux-peers" => "peers";
    "tmux-read" => "read";
    "tmux-rename" => "rename";
    "tmux-shell" => "shell";
    "tmux-shell-history" => "shell-history";
    "tmux-shell-run" => "shell-run";
    "tmux-spawn" => "spawn";
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unported_units_decline() {
        // Read the source tree's markers: the test binary has no rust/ported
        // next to it, and running a ported unit with no arguments acts.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ported");
        let markers: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert!(!markers.is_empty());
        for unit in UNITS {
            if !markers
                .iter()
                .any(|m| m.split('.').next() == Some(unit.name))
            {
                assert!((unit.run)(&[]).is_none(), "{}", unit.name);
            }
        }
    }

    #[test]
    fn tests_run_off_the_user_tmux_server() {
        // ci/rust-test-runner.sh (rust/.cargo/config.toml) clears these.
        for name in ["TMUX", "TMUX_PANE"] {
            assert!(std::env::var_os(name).is_none(), "{name} is set in a test");
        }
        let private = std::env::var_os("TMUX_AGENTS_TEST_TMUX");
        assert!(
            private.is_some(),
            "tests must run through ci/rust-test-runner.sh"
        );
        assert_eq!(std::env::var_os("TMUX_TMPDIR"), private);
    }
}
