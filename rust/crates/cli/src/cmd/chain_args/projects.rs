//! `tmux-agents chain` and `tmux-agents main-sequence`.
use super::{flag, last, plain};
use clap::{builder::OsStringValueParser, Arg, Command};
use std::{ffi::OsString, os::unix::ffi::OsStrExt};

const CHAIN: &str = r"With no DIR, pick from $PWD (default) then configured projects and
optionally scanned Git repos using fzf. An explicit DIR skips the picker.
Paths under HOME are displayed with ~. Without a terminal or fzf, warn and
use $PWD. Esc cancels without saving. Print the new pane ID to stdout.
Without --target, run inside tmux and focus the new window. With --target,
leave the new window detached. Successful launches save the directory
unless --no-save is given.

Environment:
  TMUX_MAIN_SEQUENCE_AGENT   when set, custom shell command sent to a new window
                             when unset, delegate to tmux-agents start chain --new-window
  TMUX_MAIN_SEQUENCE_CONFIG  projects file (default: tmux-agents projects config; legacy fallback)
  TMUX_MAIN_SEQUENCE_SOCKET  named tmux socket, passed with -L
  TMUX_CHAIN_SCAN_ROOT       scan Git repos at depths 1 and 2 (unset: no scan)
                             skip worktrees by default; stop at any repo

Saved paths use ~ for HOME. Existing paths are resolved relative to the
current directory for deduplication; blank lines and comments are ignored.";

pub fn chain() -> Command {
    Command::new("chain")
        .about("Start a chain in a new tmux window")
        .after_help(CHAIN)
        .args_override_self(true)
        .arg(
            Arg::new("DIR")
                .value_parser(OsStringValueParser::new())
                .help("Project directory; use -- before one that starts with -"),
        )
        .arg(flag(
            "include-worktrees",
            "Include scanned repos whose .git is a file",
        ))
        .arg(
            flag("no-save", "Do not add the directory to the projects file").overrides_with("save"),
        )
        .arg(flag("save", "Save the canonical directory (default)").overrides_with("no-save"))
        .arg(plain("filter", "QUERY", "Choose with fzf noninteractively"))
        .arg(plain("main-resume", "ID", "Resume only the selected main"))
        .arg(plain(
            "target",
            "SESSION[:INDEX]",
            "Destination session, optionally with a window index",
        ))
        .arg(plain(
            "name",
            "NAME",
            "Window name (default: directory basename)",
        ))
}

const SEQUENCE: &str = "Open configured projects in line order, then join a separate main-N client.
Settings: TMUX_MAIN_SEQUENCE_SESSION / _CONFIG / _AGENT / _SOCKET.
Config: ${XDG_CONFIG_HOME:-$HOME/.config}/tmux-agents/projects;
fallback: ~/.config/tmux-main-sequence/projects. No built-in projects.
Lines: DIR [name=NAME] [role=main] [shell] [command=CMD] [resume=ID]. Quote paths/values with spaces.
Resume fix: tmux-agents main-sequence set NAME resume=ID
Main windows autosave order, names, directories and current session IDs.
Main layout: left main, top-right board, bottom-right shell.
command= runs in the default shell, then leaves an interactive shell.
shell and command= open plain windows and ignore resume= with a warning.";

/// A projects-file edit whose fields the project config checks.
fn edit(name: &'static str, about: &'static str, fields: &'static str) -> Command {
    Command::new(name).about(about).arg(
        Arg::new("FIELDS")
            .num_args(0..)
            .trailing_var_arg(true)
            .allow_hyphen_values(true)
            .value_parser(OsStringValueParser::new())
            .help(fields),
    )
}

pub fn main_sequence() -> Command {
    let diff = Command::new("diff")
        .about("Compare the config with the live main group, read-only")
        .after_help("Exit: 0 match, 1 differences, 2 error.")
        .arg(flag("json", "Emit structured rows"));
    Command::new("main-sequence")
        .disable_help_subcommand(true)
        .about("Open configured projects as one tmux session group")
        .after_help(SEQUENCE)
        .args_conflicts_with_subcommands(true)
        .arg(last(flag(
            "add-missing",
            "Add missing window names to an existing group",
        )))
        .arg(last(flag(
            "no-attach",
            "Create no client session and do not attach",
        )))
        .subcommand(diff)
        .subcommand(edit(
            "list",
            "List configured projects",
            "Passed to the project list",
        ))
        .subcommand(edit(
            "add",
            "Add a project; --at N inserts before project N (1-based)",
            "DIR [name=NAME] [role=main] [shell] [command=CMD] [resume=ID] [--at N]",
        ))
        .subcommand(edit(
            "set",
            "Set a project's resume ID or command",
            "DIR|NAME resume=ID|command=CMD",
        ))
        .subcommand(edit(
            "unset",
            "Clear a project's resume ID or command",
            "DIR|NAME resume|command",
        ))
}

/// Errors under `diff` keep its status 2; others fail with 1.
pub fn sequence_code(args: &[OsString]) -> u8 {
    match args.first().map(|a| a.as_bytes()) {
        Some(b"diff") => 2,
        _ => 1,
    }
}
