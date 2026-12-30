pub mod create;
pub mod parse;
pub mod resume;
mod run;

use crate::units::Outcome;
use create::shell::Shell;
use create::{parsed, Fail};
use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;
use ta_tmux::cmd::Tmux;

pub fn run(args: &[OsString]) -> Outcome {
    let tmux = Tmux::from_env_or_plain();
    let code = spawn(&tmux, args).err().unwrap_or(0);
    let _ = io::stdout().flush();
    Some(ExitCode::from(code))
}

/// Parse once, as the script does, then reopen or create by the parsed
/// `--resume` and `--resume-id` values: an option word inside task text or
/// given as another option's value does not resume.
fn spawn(tmux: &Tmux, args: &[OsString]) -> Result<(), Fail> {
    if args.first().is_some_and(|a| a == "--run") {
        return run::run(tmux, args);
    }
    let mut sh = Shell::new();
    let pre = sh.prelude()?;
    let a = match parsed(args, &sh.homes) {
        Err(0) => return Ok(()),
        other => other?,
    };
    if a.resuming() || a.list_closed {
        resume::resume(tmux, sh, &pre, a)
    } else {
        create::spawn(tmux, &sh, &pre, a)
    }
}
