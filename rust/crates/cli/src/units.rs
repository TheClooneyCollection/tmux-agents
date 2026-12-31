use crate::cmd;
use std::{ffi::OsString, process::ExitCode};
/// A missing outcome is an invalid invocation at the dispatch boundary.
pub type Outcome = Option<ExitCode>;
pub struct Unit {
    pub name: &'static str,
    pub run: fn(&[OsString]) -> Outcome,
    pub public: bool,
}

macro_rules! units {
    ($($(#[$meta:meta])* $name:literal => $module:ident, $public:expr;)*) => {
        pub const UNITS: &[Unit] = &[$($(#[$meta])* Unit {
            name: $name,
            run: cmd::$module::run,
            public: $public,
        }),*];
    };
}

units! {
    "mission" => mission, true;
    "config" => config, true;
    "board" => board, true;
    "mcp" => mcp, true;
    "run" => run, true;
    "attach" => attach, true;
    "board-serve" => board_serve, true;
    "read" => read, true;
    "peek" => peek, true;
    "peers" => peers, true;
    "rename" => rename, true;
    "disconnect" => disconnect, true;
    "role" => role, true;
    "connect" => connect, true;
    "dismiss" => dismiss, true;
    "open" => open, true;
    "notes" => notes, true;
    "notes-digest" => notes_digest, true;
    "report" => report, true;
    "ask" => ask, true;
    "spawn" => spawn, true;
    "start" => start, true;
    "startup" => startup, true;
    "status" => status, true;
    "ci" => ci, true;
    "shell" => shell, true;
    "shell-run" => shell_run, true;
    "shell-history" => shell_history, true;
    "chain" => chain, true;
    "chain-config" => chain_config, true;
    "chain-profile" => chain_profile, true;
    "main-sequence" => main_sequence, true;
    "project-sync" => project_sync, true;
    "board-ui" => board_ui, true;
    "agents" => agents, true;
    // Test drivers, left out of release builds.
    #[cfg(feature = "test-units")]
    "term-replay" => term_replay, false;
    #[cfg(feature = "test-units")]
    "fixture" => fixture, false;
    "migrate-turns" => migrate, false;
    "migrate" => migrate_state, true;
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

    /// Each link name keeps its bin/ stub for one release (M151 T97w2 D3).
    #[test]
    fn every_link_has_its_bin_stub() {
        let bin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../bin");
        for link in LINKS {
            let words: Vec<&str> = [link.unit].iter().chain(link.prefix).copied().collect();
            let stub = r#"#!/bin/sh
stub=$0
while [ -L "$stub" ]; do
  target=$(readlink "$stub") || exit 1
  case "$target" in
    /*) stub=$target ;;
    *) stub=${stub%/*}/$target ;;
  esac
done
binary=${TMUX_AGENTS_RS:-${stub%/*}/tmux-agents-rs}
if [ ! -x "$binary" ] && [ -z "${TMUX_AGENTS_RS:-}" ]; then
  for file in "${XDG_DATA_HOME:-$HOME/.local/share}/tmux-agents-rs"/*/*/tmux-agents-rs; do
    [ -f "$file" ] && [ -x "$file" ] && { [ ! -x "$binary" ] || [ "$file" -nt "$binary" ]; } && binary=$file
  done
fi
[ -x "$binary" ] || { echo 'tmux-agents: run install.sh' >&2; exit 1; }
exec "$binary" __unit @ARGS@ "$@"
"#
            .replace("@ARGS@", &words.join(" "));
            let path = format!("{bin}/{}", link.name);
            assert_eq!(std::fs::read_to_string(&path).ok(), Some(stub), "{path}");
        }
        let stubs = std::fs::read_dir(bin).unwrap().count();
        assert_eq!(
            stubs,
            LINKS.len() + 1,
            "bin/ holds the stubs and tmux-agents-rs"
        );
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
