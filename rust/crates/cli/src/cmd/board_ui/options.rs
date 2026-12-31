use super::{digits, Board, HELP};
use crate::cmd::arguments::flag;
use clap::{Arg, ArgAction, ArgMatches, Command};
use std::ffi::OsString;

pub fn command() -> Command {
    let optional = |key, name| {
        Arg::new(key)
            .long(key)
            .value_name(name)
            .num_args(0..=1)
            .action(ArgAction::Append)
            .default_missing_value("\0")
    };
    Command::new("board")
        .about("Show the mission board")
        .after_help(HELP)
        .args_override_self(true)
        .arg(flag("all", "Include earlier completed missions"))
        .arg(flag("json", "Write JSON"))
        .arg(flag("current-all", "Show the full project"))
        .arg(flag("projects", "List projects"))
        .arg(flag("running", "Show active work across projects"))
        .arg(
            Arg::new("log")
                .long("log")
                .action(ArgAction::Append)
                .value_name("N")
                .value_parser(|s: &str| {
                    digits(s)
                        .then(|| s.to_owned())
                        .ok_or("expected a nonnegative integer")
                }),
        )
        .arg(optional("watch", "SECS").help("Refresh every SECS seconds (default 2)"))
        .arg(optional("serve", "PORT").help("Serve on localhost (default 8765)"))
}
fn last<'a>(m: &'a ArgMatches, key: &str, default: &'a str) -> Option<&'a str> {
    Some(
        m.get_many::<String>(key)?
            .rev()
            .find(|s| s.as_str() != "\0")
            .map_or(default, String::as_str),
    )
}
fn board(m: &ArgMatches) -> Result<Board, &'static str> {
    let view = [
        ("current-all", "current"),
        ("running", "running"),
        ("projects", "projects"),
    ]
    .into_iter()
    .filter(|(k, _)| m.get_flag(k))
    .max_by_key(|(k, _)| m.index_of(k))
    .map_or("current-running", |(_, view)| view);
    let mut b = Board {
        view,
        all: m.get_flag("all"),
        json: m.get_flag("json"),
        port: last(m, "serve", "8765").map(String::from),
        log: last(m, "log", "").map(String::from),
        ..Board::default()
    };
    if let Some(s) = last(m, "watch", "2") {
        b.interval = s.parse().unwrap_or(u64::MAX);
        if !digits(s) || b.interval == 0 {
            return Err("interval must be positive whole seconds");
        }
    }
    Ok(b)
}
pub(super) fn parse(args: &[OsString]) -> Result<Board, u8> {
    let cmd = command().bin_name("tmux-agents board").no_binary_name(true);
    let mut words = Vec::new();
    for arg in args {
        let s = arg.to_str().unwrap_or("");
        if s == "--" || s.starts_with("--") && s.contains('=') || s.starts_with("-h") && s != "-h" {
            eprintln!("error: unexpected argument '{s}'");
            return Err(2);
        }
        words.push(arg);
        if matches!(s, "-h" | "--help") {
            if words.len() > 1
                && matches!(
                    words[words.len() - 2].to_str(),
                    Some("--watch" | "--serve" | "--log")
                )
                && s == "-h"
            {
                eprintln!("error: expected a number");
                return Err(2);
            }
            break;
        }
    }
    let m = cmd.try_get_matches_from(words).map_err(|e| {
        let _ = e.print();
        if e.use_stderr() {
            2
        } else {
            0
        }
    })?;
    board(&m)
        .and_then(|mut b| {
            b.validate()?;
            Ok(b)
        })
        .map_err(|e| {
            eprintln!("{e}");
            2
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_options_keep_last_explicit_value() {
        command().debug_assert();
        let m = command()
            .no_binary_name(true)
            .try_get_matches_from(
                [
                    "--running",
                    "--projects",
                    "--watch",
                    "4",
                    "--watch",
                    "--serve",
                    "0",
                    "--serve",
                ]
                .map(OsString::from),
            )
            .unwrap();
        let b = board(&m).unwrap();
        assert_eq!(b.view, "projects");
        assert_eq!(b.interval, 4);
        assert_eq!(b.port.as_deref(), Some("0"));
    }
}
