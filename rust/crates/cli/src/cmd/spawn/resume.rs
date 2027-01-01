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

/// The names tmux may report as this process's command: the file it was
/// started from (a command link or the binary itself) and the binary.
fn self_names() -> Vec<OsString> {
    let argv0 = std::env::args_os().next().unwrap_or_default();
    let exe = std::env::current_exe().unwrap_or_default();
    let base = |p: &std::path::Path| p.file_name().map(OsString::from);
    [
        base(argv0.as_ref()),
        base(&exe),
        base(&ta_core::exe::current()),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// A closed agent reopened from parsed arguments, after the script's
/// top-level prelude.
pub(super) fn resume(tmux: &Tmux, mut sh: Shell, pre: &Prelude, a: Args) -> Result<(), Fail> {
    if let Some(warning) = separator_warning(&a) {
        eprintln!("{warning}");
    }
    check_sub_exit(&pre.sub_exit).or_else(die)?;
    match a.here {
        true => native::init_here(tmux, &sh, &self_names())?,
        false => native::init(tmux, &sh)?,
    };
    if a.list_closed {
        return pick::list(&mut pick::Live::new(tmux, "tmux-spawn", "", ()));
    }
    let id = pick::closed(&mut pick::Live::new(tmux, "tmux-spawn", "", ()), &a)?;
    let sub_exit = pre.sub_exit.to_string_lossy().into_owned();
    reopen::reopen(tmux, &mut sh, &a, &id, &sub_exit)
}
