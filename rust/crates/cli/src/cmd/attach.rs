//! `tmux-agents attach [--input] NAME` (`bin/tmux-agents-attach` `main`).

use super::arguments;
use crate::units::Outcome;
use clap::{Arg, Command};
use std::{ffi::OsString, process::ExitCode};
use ta_term::attach;

pub fn command() -> Command {
    Command::new("attach")
        .about("Attach to an agent (experimental)")
        .after_help(super::run::EXPERIMENTAL)
        .infer_long_args(true)
        .args_override_self(true)
        .arg(arguments::flag("input", "Take keyboard and resize control"))
        .arg(Arg::new("NAME").required(true).help("Agent to attach to"))
}

pub fn run(args: &[OsString]) -> Outcome {
    let m = match arguments::parse(command().bin_name("tmux-agents attach"), args) {
        Ok(m) => m,
        Err(code) => return Some(arguments::usage_status(code)),
    };
    let (input, name) = (m.get_flag("input"), arguments::value(&m, "NAME"));
    match attach::attach(name, input) {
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

    /// `Ok((input, name))`, `Err(true)` for help, `Err(false)` for a usage error.
    fn parsed(args: &[&str]) -> Result<(bool, String), bool> {
        match command().try_get_matches_from(std::iter::once("attach").chain(args.iter().copied()))
        {
            Ok(m) => Ok((m.get_flag("input"), arguments::value(&m, "NAME").into())),
            Err(e) => Err(!e.use_stderr()),
        }
    }

    fn attach(input: bool, name: &str) -> Result<(bool, String), bool> {
        Ok((input, name.into()))
    }

    #[test]
    fn help_and_invalid_invocations_are_final() {
        assert_eq!(run(&[]), Some(ExitCode::from(2)));
        assert_eq!(run(&["--help".into()]), Some(ExitCode::SUCCESS));
        assert_eq!(run(&["-x".into()]), Some(ExitCode::from(2)));
        // A trailing -h after too many names is a usage error, not help.
        let extra = ["a", "b", "-h"].map(OsString::from);
        assert_eq!(run(&extra), Some(ExitCode::from(2)));
    }
    #[test]
    fn parses_flags_and_names() {
        assert_eq!(parsed(&["desk"]), attach(false, "desk"));
        assert_eq!(parsed(&["--in", "a"]), attach(true, "a"));
        assert_eq!(parsed(&["--input", "desk"]), attach(true, "desk"));
        assert_eq!(parsed(&["desk", "--input"]), attach(true, "desk"));
        assert_eq!(
            parsed(&["--input", "--input", "desk"]),
            attach(true, "desk")
        );
        assert_eq!(parsed(&["--", "-h"]), attach(false, "-h"));
        assert_eq!(parsed(&["-"]), attach(false, "-"));
        assert_eq!(parsed(&["--help"]), Err(true));
        assert_eq!(parsed(&["--he"]), Err(true));
        for args in [
            &[][..],
            &["a", "b"],
            &["a", "b", "-h"],
            &["--input=1", "a"],
            &["-x"],
        ] {
            assert_eq!(parsed(args), Err(false), "{args:?}");
        }
    }
}
