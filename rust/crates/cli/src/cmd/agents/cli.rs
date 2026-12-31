use super::{
    super::{arguments, chain_args},
    chip,
};
use crate::units::Outcome;
use clap::{Arg, Command};
use clap_complete::Shell;
use std::{ffi::OsString, io, process::ExitCode};

fn root() -> Command {
    Command::new("tmux-agents")
        .version(crate::version::text())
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
        .subcommand(super::super::attach::command())
        .subcommand(super::super::run::command())
        .subcommand(super::super::mcp::command())
        .subcommand(super::super::ci::command())
        .subcommand(super::super::migrate_state::command())
        .subcommand(generate())
        .subcommands(chain_args::family())
        .subcommand(Command::new("list").about("List agent names"))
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

/// A `tmux-agents` subcommand or its alias: the user CLI owns this word.
pub(super) fn is_selector(word: &str) -> bool {
    root().find_subcommand(word).is_some()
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
        for mut cmd in standalone() {
            let name = cmd.get_name().to_owned();
            bytes.push(b'\n');
            clap_complete::generate(shell, &mut cmd, name, &mut bytes);
        }
        std::io::Write::write_all(&mut out, &bytes)
    } else {
        manual(&mut out)
    };
    if let Err(e) = result {
        eprintln!("tmux-agents generate: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn standalone() -> Vec<Command> {
    let mut commands = arguments::messaging::commands();
    commands.push(arguments::peers());
    commands
}

fn manual(out: &mut dyn io::Write) -> io::Result<()> {
    clap_mangen::Man::new(root()).render(out)?;
    for cmd in standalone() {
        writeln!(out, ".SH {}", cmd.get_name())?;
        let man = clap_mangen::Man::new(cmd);
        man.render_synopsis_section(out)?;
        man.render_options_section(out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hidden_unit_word_stays_out_of_help_completions_and_man() {
        let mut text = root().render_long_help().to_string();
        for shell in [Shell::Bash, Shell::Zsh, Shell::Fish] {
            let mut bytes = Vec::new();
            clap_complete::generate(shell, &mut root(), "tmux-agents", &mut bytes);
            text.push_str(&String::from_utf8(bytes).unwrap());
        }
        let mut bytes = Vec::new();
        manual(&mut bytes).unwrap();
        text.push_str(&String::from_utf8(bytes).unwrap());
        assert!(!text.contains(ta_core::exe::UNIT));
        assert!(!is_selector(ta_core::exe::UNIT));
    }
    #[test]
    fn standalone_tools_have_reference_sections_and_are_not_root_selectors() {
        let mut bytes = Vec::new();
        manual(&mut bytes).unwrap();
        let page = String::from_utf8(bytes).unwrap();
        for command in standalone() {
            let name = command.get_name();
            assert!(page.contains(&format!(".SH {name}\n")));
            assert!(root().find_subcommand(name).is_none());
        }
    }

    #[test]
    fn version_flags_print_name_and_version() {
        let line = format!("tmux-agents {}\n", crate::version::text());
        for flag in ["--version", "-V"] {
            let e = root()
                .try_get_matches_from(["tmux-agents", flag])
                .unwrap_err();
            assert_eq!(e.kind(), clap::error::ErrorKind::DisplayVersion);
            assert_eq!(e.render().to_string(), line);
        }
        let e = arguments::messaging::read()
            .try_get_matches_from(["tmux-read", "-V"])
            .unwrap_err();
        assert_eq!(e.kind(), clap::error::ErrorKind::DisplayVersion);
    }
}
