//! `bin/tmux-spawn --resume NAME | --resume-id ID [--here]`: reopen a
//! closed sub agent with its conversation, hidden or in this shell pane,
//! then deliver what waited for it. `bin/tmux-spawn` lines 540 to 664.
//!
//! `--list-closed` takes this path too: it lists after the same checks.
//! The `lib.sh` helpers with a Rust port run from the create path's
//! `native`; the rest run through its [`Shell`], as the script calls them.

mod launch;
mod pick;
mod reopen;

use super::create::shell::{Prelude, Shell};
use super::create::{die, native, Fail};
use super::parse::{check_sub_exit, separator_warning, Args};
use std::ffi::OsString;
use ta_tmux::cmd::Tmux;

/// This binary's file name, as tmux reports a pane's current command.
fn self_name() -> OsString {
    let exe = std::env::current_exe().unwrap_or_default();
    exe.file_name().map(OsString::from).unwrap_or_default()
}

/// A closed agent reopened from parsed arguments, after the script's
/// top-level prelude.
pub(super) fn resume(tmux: &Tmux, mut sh: Shell, pre: &Prelude, a: Args) -> Result<(), Fail> {
    if let Some(warning) = separator_warning(&a) {
        eprintln!("{warning}");
    }
    check_sub_exit(&pre.sub_exit).or_else(die)?;
    match a.here {
        true => native::init_here(tmux, &sh, &self_name())?,
        false => native::init(tmux, &sh)?,
    };
    if a.list_closed {
        return pick::list(tmux);
    }
    let id = pick::closed(tmux, &a)?;
    let sub_exit = pre.sub_exit.to_string_lossy().into_owned();
    reopen::reopen(tmux, &mut sh, &a, &id, &sub_exit)
}
