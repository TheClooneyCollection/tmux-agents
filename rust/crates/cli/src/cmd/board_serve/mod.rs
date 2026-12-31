pub mod http;
pub mod views;

use crate::units::Outcome;
use std::ffi::OsString;

pub fn run(args: &[OsString]) -> Outcome {
    http::run(args)
}

// This internal unit requires the port first and ignores unrelated tail words.
fn parse(args: &[OsString]) -> Option<clap::ArgMatches> {
    use clap::{Arg, ArgAction, Command};
    args.first()?.to_str()?.trim().parse::<u16>().ok()?;
    Command::new("board-serve")
        .no_binary_name(true)
        .disable_help_flag(true)
        .args_override_self(true)
        .arg(Arg::new("PORT").required(true))
        .arg(super::arguments::flag("ensure", "Reuse an existing board"))
        .arg(
            Arg::new("session")
                .long("session")
                .num_args(0..=1)
                .action(ArgAction::Append)
                .allow_hyphen_values(true)
                .value_parser(clap::value_parser!(OsString)),
        )
        .arg(
            Arg::new("extra")
                .num_args(0..)
                .allow_hyphen_values(true)
                .value_parser(clap::value_parser!(OsString)),
        )
        .try_get_matches_from(args)
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn server_session_and_ensure() {
        let m = parse(&["0", "--ensure", "--session", "owner"].map(OsString::from)).unwrap();
        assert!(m.get_flag("ensure"));
        assert_eq!(m.get_one::<OsString>("session").unwrap(), "owner");
    }
}
