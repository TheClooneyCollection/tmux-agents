//! `tmux-agents attach [--input] NAME` (`bin/tmux-agents-attach` `main`).

use crate::units::Outcome;
use std::{env, ffi::OsString, process::ExitCode};
use ta_term::{attach, pty::Error};

const HELP: &str = "usage: tmux-agents attach [-h] [--input] NAME

Experimental: tested with stub agents; behaviour may change.

positional arguments:
  NAME

options:
  -h, --help  show this help message and exit
  --input     take keyboard and resize control
";

#[derive(Debug, PartialEq)]
enum Args {
    Help,
    Attach { input: bool, name: String },
}

/// argparse for the spellings this port handles: `-h`, `--help`, `--input`,
/// `--` and one NAME. `None` (abbreviations, `--input=`, unknown options,
/// missing or extra names) leaves the wording of the error to Python.
fn parse(args: &[OsString]) -> Option<Args> {
    let (mut input, mut literal, mut names) = (false, false, Vec::new());
    for arg in args {
        let arg = arg.to_str()?;
        if literal || arg == "-" || !arg.starts_with('-') {
            names.push(arg);
            continue;
        }
        match arg {
            "--" => literal = true,
            "--input" => input = true,
            // argparse prints help as soon as it reaches the flag.
            "-h" | "--help" => return Some(Args::Help),
            _ => return None,
        }
    }
    match names[..] {
        [name] => Some(Args::Attach {
            input,
            name: name.to_owned(),
        }),
        _ => None,
    }
}

/// argparse colours help for a terminal or on request and wraps it to
/// `COLUMNS`; only plain 80 column help is printed here.
fn plain_help() -> bool {
    let set = |name| env::var_os(name).is_some();
    !(ta_term::pty::isatty(1) || set("COLUMNS") || set("FORCE_COLOR") || set("PYTHON_COLORS"))
}

pub fn run(args: &[OsString]) -> Outcome {
    let (input, name) = match parse(args)? {
        Args::Help if plain_help() => {
            print!("{HELP}");
            return Some(ExitCode::SUCCESS);
        }
        Args::Help => return None,
        Args::Attach { input, name } => (input, name),
    };
    match attach::attach(&name, input) {
        Ok(()) => Some(ExitCode::SUCCESS),
        // Only before anything ran: Python takes over.
        Err(Error::Registry(_)) => None,
        Err(e) => {
            eprintln!("tmux-agents attach: {e}");
            Some(ExitCode::from(1))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Option<Args> {
        parse(&args.iter().map(OsString::from).collect::<Vec<_>>())
    }

    fn attach(input: bool, name: &str) -> Option<Args> {
        let name = name.to_owned();
        Some(Args::Attach { input, name })
    }

    #[test]
    fn parses_like_argparse_or_declines() {
        assert_eq!(parsed(&["desk"]), attach(false, "desk"));
        assert_eq!(parsed(&["--input", "desk"]), attach(true, "desk"));
        assert_eq!(parsed(&["desk", "--input"]), attach(true, "desk"));
        assert_eq!(parsed(&["--", "-h"]), attach(false, "-h"));
        assert_eq!(parsed(&["-"]), attach(false, "-"));
        assert_eq!(parsed(&["a", "b", "-h"]), Some(Args::Help));
        assert_eq!(parsed(&["--help"]), Some(Args::Help));
        for args in [
            &[][..],
            &["a", "b"],
            &["--in", "a"],
            &["--input=1", "a"],
            &["-x"],
        ] {
            assert_eq!(parsed(args), None, "{args:?}");
        }
    }
}
