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
    "report" => report, Script("tmux-agent-report");
    "ask" => ask, Script("tmux-ask");
    "spawn" => spawn, Script("tmux-spawn");
    "start" => start, Script("tmux-agents-start");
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
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unported_units_decline() {
        let markers = crate::markers();
        for unit in UNITS {
            if !markers
                .iter()
                .any(|m| m.split('.').next() == Some(unit.name))
            {
                assert!((unit.run)(&[]).is_none(), "{}", unit.name);
            }
        }
    }
}
