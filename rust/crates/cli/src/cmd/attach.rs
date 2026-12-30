//! `tmux-agents attach [--input] NAME` (`bin/tmux-agents-attach` `main`).

use crate::units::Outcome;
use std::{ffi::OsString, process::ExitCode};
use ta_term::attach;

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
            s if "--input".starts_with(s) => input = true,
            // argparse prints help as soon as it reaches the flag.
            s if s == "-h" || "--help".starts_with(s) => return Some(Args::Help),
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

pub fn run(args: &[OsString]) -> Outcome {
    let (input, name) = match parse(args) {
        None => {
            eprint!("{HELP}");
            return Some(ExitCode::from(2));
        }
        Some(Args::Help) => {
            print!("{HELP}");
            return Some(ExitCode::SUCCESS);
        }
        Some(Args::Attach { input, name }) => (input, name),
    };
    match attach::attach(&name, input) {
        Ok(()) => Some(ExitCode::SUCCESS),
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
    fn help_and_invalid_invocations_are_final() {
        assert_eq!(run(&[]), Some(ExitCode::from(2)));
        assert_eq!(run(&["--help".into()]), Some(ExitCode::SUCCESS));
    }
    #[test]
    fn parses_flags_and_names() {
        assert_eq!(parsed(&["desk"]), attach(false, "desk"));
        assert_eq!(parsed(&["--in", "a"]), attach(true, "a"));
        assert_eq!(parsed(&["--input", "desk"]), attach(true, "desk"));
        assert_eq!(parsed(&["desk", "--input"]), attach(true, "desk"));
        assert_eq!(parsed(&["--", "-h"]), attach(false, "-h"));
        assert_eq!(parsed(&["-"]), attach(false, "-"));
        assert_eq!(parsed(&["a", "b", "-h"]), Some(Args::Help));
        assert_eq!(parsed(&["--help"]), Some(Args::Help));
        for args in [&[][..], &["a", "b"], &["--input=1", "a"], &["-x"]] {
            assert_eq!(parsed(args), None, "{args:?}");
        }
    }
}
