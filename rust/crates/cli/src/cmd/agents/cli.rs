use super::{super::arguments, chip};
use crate::units::Outcome;
use clap::{Arg, Command};
use clap_complete::Shell;
use std::{ffi::OsString, io, process::ExitCode};

fn root() -> Command {
    let mut cmd = Command::new("tmux-agents")
        .about("List agents and persistent shells with a live preview (prefix + a)")
        .after_help(chip::KEYS)
        .disable_help_subcommand(true)
        .arg(
            Arg::new("client")
                .long("client")
                .value_name("NAME")
                .help("Select the tmux client"),
        )
        .subcommand(arguments::open())
        .subcommand(crate::cmd::mission::command())
        .subcommand(crate::cmd::board_ui::command())
        .subcommand(arguments::status().visible_alias("resume"))
        .subcommand(generate());
    for (name, about) in [
        ("attach", "Attach to an agent (experimental)"),
        ("run", "Run an agent (experimental)"),
        ("list", "List agent names"),
        ("mcp", "Serve MCP over stdio (experimental)"),
        ("role", "Claim a role ROLE for this pane"),
        ("ci", "Inspect CI runs"),
        ("start", "Start an agent or chain"),
        ("chain-config", "Configure agent roles"),
        ("chain-profile", "Manage chain profiles"),
        ("main-sequence", "Manage the project session group"),
        ("chain", "Pick a project"),
    ] {
        cmd = cmd.subcommand(Command::new(name).about(about));
    }
    cmd
}

fn generate() -> Command {
    Command::new("generate")
        .about("Write a shell completion or manual page to stdout")
        .subcommand_required(true)
        .disable_help_subcommand(true)
        .subcommand(
            Command::new("completion").arg(
                Arg::new("SHELL")
                    .required(true)
                    .value_parser(clap::value_parser!(Shell)),
            ),
        )
        .subcommand(Command::new("man"))
}

pub(super) fn dispatch(args: &[OsString]) -> Outcome {
    // Parse the selector only. Each unit owns its tail, including opaque agent arguments.
    let selector = args.first()?.to_str()?;
    if selector == "generate" {
        return Some(render(&args[1..]));
    }
    let command = root();
    if command.find_subcommand(selector).is_some() {
        return chip::launch(args, selector);
    }
    match arguments::parse(command, &args[..1]) {
        Ok(_) => Some(ExitCode::FAILURE),
        Err(code) => Some(code),
    }
}

fn render(args: &[OsString]) -> ExitCode {
    let m = match arguments::parse(generate().bin_name("tmux-agents generate"), args) {
        Ok(m) => m,
        Err(code) => return code,
    };
    let mut out = io::stdout().lock();
    let result = if let Some(sub) = m.subcommand_matches("completion") {
        let shell = *sub.get_one::<Shell>("SHELL").unwrap();
        let mut bytes = Vec::new();
        clap_complete::generate(shell, &mut root(), "tmux-agents", &mut bytes);
        std::io::Write::write_all(&mut out, &bytes)
    } else {
        clap_mangen::Man::new(root()).render(&mut out)
    };
    if let Err(e) = result {
        eprintln!("tmux-agents generate: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
