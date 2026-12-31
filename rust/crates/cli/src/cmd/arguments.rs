use clap::{builder::NonEmptyStringValueParser, Arg, ArgAction, ArgMatches, Command};
use std::{ffi::OsString, process::ExitCode};

pub fn flag(name: &'static str, help: &'static str) -> Arg {
    Arg::new(name)
        .long(name)
        .action(ArgAction::SetTrue)
        .help(help)
}

fn from() -> Arg {
    Arg::new("from")
        .long("from")
        .value_name("ME")
        .allow_hyphen_values(true)
        .help("Identify the calling agent")
}

pub fn peers() -> Command {
    Command::new("tmux-peers")
        .about("List connected agents")
        .args_override_self(true)
        .arg(from())
        .arg(flag("ids", "Include agent IDs"))
        .arg(flag("me", "Print only my name"))
        .arg(flag("refresh", "Refresh pane labels"))
}

pub fn status() -> Command {
    Command::new("status")
        .about("Show agent and mission status")
        .args_override_self(true)
        .arg(from().value_parser(NonEmptyStringValueParser::new()))
        .arg(flag("notes", "Read pending notes"))
        .arg(flag("handoff", "Read the project handoff"))
        .arg(
            Arg::new("missions")
                .long("missions")
                .value_parser(["full"])
                .help("Show all mission details"),
        )
        .arg(Arg::new("PEER"))
}

pub fn open() -> Command {
    Command::new("open")
        .about("Open an agent pane")
        .arg(from().value_parser(NonEmptyStringValueParser::new()))
        .arg(
            Arg::new("NAME")
                .required(true)
                .value_parser(NonEmptyStringValueParser::new()),
        )
}

pub fn value<'a>(matches: &'a ArgMatches, key: &str) -> &'a str {
    matches.get_one::<String>(key).map_or("", String::as_str)
}

pub fn parse(command: Command, args: &[OsString]) -> Result<ArgMatches, ExitCode> {
    // Existing pane commands take separate option values. A literal --from
    // value may itself look like an option, including "--".
    if matches!(command.get_name(), "open" | "status" | "tmux-peers") {
        let mut words = args.iter();
        while let Some(word) = words.next() {
            match word.to_str() {
                Some("--from") => {
                    words.next();
                }
                Some("-h" | "--help") => break,
                Some(s)
                    if matches!(s, "-" | "--")
                        || s.starts_with("-h")
                        || (s.starts_with("--") && s.contains('=')) =>
                {
                    eprintln!("error: unexpected argument '{s}'");
                    return Err(ExitCode::FAILURE);
                }
                _ => {}
            }
        }
    }
    command
        .no_binary_name(true)
        .try_get_matches_from(args)
        .map_err(|e| {
            let _ = e.print();
            match e.kind() {
                clap::error::ErrorKind::InvalidUtf8 => ExitCode::from(2),
                _ if e.use_stderr() => ExitCode::FAILURE,
                _ => ExitCode::SUCCESS,
            }
        })
}
pub mod messaging;
