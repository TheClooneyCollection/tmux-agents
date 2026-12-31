//! `tmux-shell` arguments.

use super::{
    super::arguments::{self, value},
    Options,
};
use clap::{builder::NonEmptyStringValueParser, Arg, Command};
use std::{ffi::OsString, os::unix::ffi::OsStrExt, process::ExitCode};

pub fn command() -> Command {
    let value = |name: &'static str, meta: &'static str, help: &'static str| {
        Arg::new(name)
            .long(name)
            .value_name(meta)
            .allow_hyphen_values(true)
            .value_parser(NonEmptyStringValueParser::new())
            .overrides_with(name)
            .help(help)
    };
    Command::new("tmux-shell")
        .version(crate::version::text())
        .about("Open a persistent shell or command pane")
        .arg(value("from", "AGENT", "Open it for this agent"))
        .arg(value("client", "CLIENT", "Show it on this tmux client"))
        .arg(value("pane", "OPENER", "Open it beside this pane"))
        .arg(
            Arg::new("command")
                .long("command")
                .value_name("CMD")
                .allow_hyphen_values(true)
                .value_parser(clap::value_parser!(OsString))
                .conflicts_with("pick")
                .help("Run CMD in a command pane"),
        )
        .arg(arguments::flag("pick", "Pick CMD from shell history"))
        .arg(value(
            "clear-command",
            "ID",
            "Remove a finished command record",
        ))
}
pub(super) fn options(args: &[OsString]) -> std::result::Result<Options, ExitCode> {
    let m = arguments::strict(command(), args)?;
    Ok(Options {
        from: value(&m, "from").into(),
        client: value(&m, "client").into(),
        opener: value(&m, "pane").into(),
        clear: value(&m, "clear-command").into(),
        pick: m.get_flag("pick"),
        raw: m
            .get_one::<OsString>("command")
            .map(|c| c.as_bytes().to_vec()),
    })
}
