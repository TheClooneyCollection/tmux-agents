//! `tmux-agents start`: an agent or role, or `start chain`.
use super::{flag, last, plain, role_value, text, with_roles, word};
use clap::{builder::OsStringValueParser, Arg, Command};

fn agent_args() -> [Arg; 4] {
    [
        text("name", "NAME", "Name the agent pane"),
        flag("exact", "Use NAME exactly, without the name format"),
        role_value(Arg::new("role").long("role")).help("Start the agent in this role"),
        Arg::new("ARGS")
            .num_args(0..)
            .last(true)
            .value_parser(OsStringValueParser::new())
            .help("Arguments passed to the agent, after --"),
    ]
}

fn chain_command() -> Command {
    // Repeats keep the last value, except --profile and the role flags.
    let cmd = Command::new("chain")
        .about("Start a chain in this pane or a new window")
        .arg(
            Arg::new("DIR")
                .value_parser(OsStringValueParser::new())
                .help("Project directory"),
        )
        .arg(last(flag("new-window", "Start the chain in a new window")))
        .arg(last(plain(
            "target",
            "SESSION[:INDEX]",
            "Destination session, optionally with a window index",
        )))
        .arg(last(plain("name", "NAME", "Window name")))
        .arg(plain("profile", "NAME", "Use this saved chain profile"))
        .arg(last(flag("pick", "Pick a profile with fzf")))
        .arg(last(flag("no-pick", "Do not pick a profile")))
        .arg(last(
            Arg::new("main-resume")
                .long("main-resume")
                .value_name("ID")
                .num_args(0..=1)
                .default_missing_value("")
                .value_parser(OsStringValueParser::new())
                .help("Resume the main, by session ID when given"),
        ));
    with_roles(cmd, word())
}

pub fn start() -> Command {
    Command::new("start")
        .disable_help_subcommand(true)
        .about("Start an agent, a role or a chain")
        .args_conflicts_with_subcommands(true)
        .subcommand_negates_reqs(true)
        .arg(
            Arg::new("AGENT")
                .required(true)
                .value_parser(OsStringValueParser::new())
                .help("An agent profile, executable on PATH or chain role"),
        )
        .args(agent_args())
        .subcommand(chain_command())
}

/// The options after AGENT. Help stays an unknown argument here, as before.
pub fn agent_tail() -> Command {
    Command::new("start")
        .disable_help_subcommand(true)
        .bin_name("tmux-agents start AGENT")
        .disable_help_flag(true)
        .args_override_self(true)
        .args(agent_args())
}

/// The options after `start chain`.
pub fn chain_tail() -> Command {
    chain_command()
        .bin_name("tmux-agents start chain")
        .disable_help_flag(true)
}

/// Help for `start` or `start chain`, as clap renders it.
pub fn help(chain: bool) -> String {
    let mut cmd = start().bin_name("tmux-agents start");
    if chain {
        cmd.build();
        let sub = cmd.find_subcommand_mut("chain").unwrap();
        return sub.render_help().to_string();
    }
    cmd.render_help().to_string()
}
