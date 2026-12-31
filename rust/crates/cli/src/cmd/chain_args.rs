//! Clap command families for the chain, role, start and project commands.
//! Each unit parses its own tail with these; `tmux-agents` registers them
//! so completions and the manual page list every option.
pub mod projects;
pub mod start;

use super::arguments::flag;
use clap::{
    builder::{OsStringValueParser, PossibleValuesParser, TypedValueParser},
    Arg, ArgMatches, Command,
};
use std::{ffi::OsString, os::unix::ffi::OsStrExt, process::ExitCode};
use ta_core::roles::ROLES;

/// The family's commands under `tmux-agents`, for dispatch, completions and the manual.
pub fn family() -> [Command; 6] {
    [
        role(),
        start::start(),
        chain_config(),
        chain_profile(),
        projects::main_sequence(),
        projects::chain(),
    ]
}

/// Every role name a role argument accepts; `secondary` aliases `interface`.
fn role_names() -> PossibleValuesParser {
    PossibleValuesParser::new(ROLES.into_iter().chain(["secondary"]))
}

/// A positional or option value naming one chain role.
fn role_value(arg: Arg) -> Arg {
    arg.value_name("ROLE")
        .value_parser(role_names().map(OsString::from))
}

/// Any nonempty value, raw bytes included.
fn nonempty() -> impl TypedValueParser<Value = OsString> {
    OsStringValueParser::new().try_map(|v| match v.is_empty() {
        true => Err("the value must not be empty"),
        false => Ok(v),
    })
}

/// A nonempty value that may start with one dash but not with `--`.
fn word() -> impl TypedValueParser<Value = OsString> {
    nonempty().try_map(|v| match v.as_bytes().starts_with(b"--") {
        true => Err("the value must not start with --"),
        false => Ok(v),
    })
}

/// A repeated option keeps its last value instead of failing.
fn last(arg: Arg) -> Arg {
    let id = arg.get_id().clone();
    arg.overrides_with(id)
}

/// `--NAME VALUE` taking any nonempty value, even one that looks like an option.
fn text(name: &'static str, value: &'static str, help: &'static str) -> Arg {
    Arg::new(name)
        .long(name)
        .value_name(value)
        .help(help)
        .allow_hyphen_values(true)
        .value_parser(nonempty())
}

/// `--NAME VALUE` whose value must not start with `--`.
fn plain(name: &'static str, value: &'static str, help: &'static str) -> Arg {
    text(name, value, help).value_parser(word())
}

/// One `--ROLE AGENT` override per chain role, `--secondary` aliasing `--interface`.
fn with_roles(mut cmd: Command, value: impl TypedValueParser<Value = OsString>) -> Command {
    for role in ROLES {
        let mut arg = Arg::new(role)
            .long(role)
            .value_name("AGENT")
            .help(format!("Use AGENT for the {role} role"))
            .allow_hyphen_values(true)
            .value_parser(value.clone());
        if role == "interface" {
            arg = arg.visible_alias("secondary");
        }
        cmd = cmd.arg(arg);
    }
    cmd
}

/// The role overrides as `--ROLE AGENT` pairs, for `roles::parse_options`.
pub fn overrides(m: &ArgMatches) -> Vec<OsString> {
    let mut out = Vec::new();
    for role in ROLES {
        if let Some(agent) = m.get_one::<OsString>(role) {
            out.extend([format!("--{role}").into(), agent.clone()]);
        }
    }
    out
}

pub fn os<'a>(m: &'a ArgMatches, key: &str) -> &'a [u8] {
    m.get_one::<OsString>(key).map_or(b"", |v| v.as_bytes())
}

/// Parse a unit's arguments without a binary name.
pub fn matches(cmd: Command, args: &[OsString]) -> Result<ArgMatches, clap::Error> {
    cmd.no_binary_name(true).try_get_matches_from(args)
}

/// Print help (success) or a usage error (exit `code`).
pub fn report(e: &clap::Error, code: u8) -> ExitCode {
    let _ = e.print();
    match e.use_stderr() {
        true => ExitCode::from(code),
        false => ExitCode::SUCCESS,
    }
}

/// A usage error as one line of text, for units that print their own prefix.
pub fn message(e: &clap::Error) -> String {
    let text = e.render().to_string();
    let text = text.strip_prefix("error: ").unwrap_or(&text);
    text.trim_end().to_owned()
}

pub fn parse(cmd: Command, args: &[OsString], code: u8) -> Result<ArgMatches, ExitCode> {
    matches(cmd, args).map_err(|e| report(&e, code))
}

pub fn role() -> Command {
    Command::new("role")
        .about("Claim a chain role for this pane")
        .args_override_self(true)
        .arg(role_value(Arg::new("ROLE").required(true)).help("The role to claim"))
        .arg(text("from", "ME", "Identify the calling agent"))
}

const CHAIN_CONFIG: &str =
    "Set args are space-separated without quoting; whitespace inside an argument is rejected.
Prints TSV role and agent, optionally args then source; one role without flags prints its agent.
Outside tmux (TMUX unset), only environment and defaults apply; an inaccessible TMUX is an error.
In a named chain, shows future role settings; otherwise shows legacy defaults.";

pub fn chain_config() -> Command {
    let set = Command::new("set")
        .about("Set the agent and arguments of a role")
        .arg(role_value(Arg::new("ROLE").required(true)))
        .arg(
            Arg::new("AGENT")
                .required(true)
                .value_parser(OsStringValueParser::new()),
        )
        .arg(
            Arg::new("ARGS")
                .num_args(0..)
                .last(true)
                .value_parser(OsStringValueParser::new())
                .help("Agent arguments, after --"),
        );
    let cmd = Command::new("chain-config")
        .disable_help_subcommand(true)
        .about("Show or set the agent of each chain role")
        .after_help(CHAIN_CONFIG)
        .args_conflicts_with_subcommands(true)
        .arg(role_value(Arg::new("ROLE")).help("Show only this role"))
        .arg(text("from", "NAME", "Show the chain of this agent"))
        .arg(flag("args", "Include role arguments"))
        .arg(flag(
            "sources",
            "Include where each role setting comes from",
        ))
        .subcommand(set);
    with_roles(cmd, nonempty())
}

/// The fields the query and set paths read, from clap's matches.
pub fn config_fields(args: &[OsString]) -> Result<Vec<Vec<u8>>, ExitCode> {
    let cmd = chain_config().bin_name("tmux-agents chain-config");
    let m = parse(cmd, args, 1)?;
    if let Some(set) = m.subcommand_matches("set") {
        let mut argv = vec![
            b"set".to_vec(),
            os(set, "ROLE").to_vec(),
            os(set, "AGENT").to_vec(),
        ];
        if let Some(tail) = set.get_many::<OsString>("ARGS") {
            argv.push(b"--".to_vec());
            argv.extend(tail.map(|a| a.as_bytes().to_vec()));
        }
        // The set checks (role names, agent and argument bytes) live in the config unit.
        return super::config::chain_fields(b"chain-config", &argv).map_err(|e| {
            let _ = std::io::Write::write_all(&mut std::io::stderr(), &e.stderr);
            ExitCode::FAILURE
        });
    }
    let bit = |key: &str| vec![b'0' + u8::from(m.get_flag(key))];
    let mut out = vec![
        b"query".to_vec(),
        os(&m, "ROLE").to_vec(),
        os(&m, "from").to_vec(),
    ];
    out.extend([bit("sources"), bit("args")]);
    out.extend(overrides(&m).iter().map(|a| a.as_bytes().to_vec()));
    Ok(out)
}

pub fn chain_profile() -> Command {
    let name = || {
        Arg::new("NAME")
            .required(true)
            .value_parser(OsStringValueParser::new())
    };
    let default = Command::new("default")
        .disable_help_subcommand(true)
        .about("Show, set or clear the default profile")
        .subcommand(
            Command::new("set")
                .about("Set the default profile")
                .arg(name()),
        )
        .subcommand(Command::new("clear").about("Clear the default profile"));
    let save = Command::new("save").about("Save a profile from FILE or stdin (-)");
    let file = Arg::new("FILE")
        .required(true)
        .allow_hyphen_values(true)
        .value_parser(OsStringValueParser::new());
    let validate = flag("validate-rows", "Validate profile rows on stdin").hide(true);
    Command::new("chain-profile")
        .disable_help_subcommand(true)
        .about("Manage saved chain profiles")
        .args_conflicts_with_subcommands(true)
        .arg(validate)
        .subcommand(Command::new("list").about("List saved profiles"))
        .subcommand(Command::new("show").about("Print a profile").arg(name()))
        .subcommand(save.arg(name()).arg(file))
        .subcommand(Command::new("delete").about("Delete a profile").arg(name()))
        .subcommand(default)
        .subcommand(
            Command::new("use")
                .about("Switch the running chain to a profile")
                .arg(name().value_parser(nonempty()))
                .arg(text("from", "MAIN", "Identify the chain main")),
        )
}

/// Catalog arity errors keep the catalog's status 255; others fail with 1.
pub fn profile_code(args: &[OsString]) -> u8 {
    let word = |i: usize| args.get(i).map(|a| a.as_bytes());
    match (word(0), word(1)) {
        (Some(b"list" | b"show" | b"save" | b"delete"), _) => 255,
        (Some(b"default"), Some(b"set" | b"clear")) => 255,
        _ => 1,
    }
}
