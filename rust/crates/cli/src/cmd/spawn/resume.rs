//! `bin/tmux-spawn --resume NAME | --resume-id ID [--here]`: reopen a
//! closed sub agent with its conversation, hidden or in this shell pane,
//! then deliver what waited for it. `bin/tmux-spawn` lines 540 to 664.
//!
//! `--run` and `--list-closed` decline and stay in bash. Stateful `lib.sh`
//! helpers run through the create path's [`Shell`], as the script calls them.

mod launch;
mod pick;
mod reopen;

use super::create::shell::{Prelude, Shell};
use super::create::{die, Fail};
use super::parse::{check_sub_exit, separator_warning, Args};
use std::ffi::OsString;
use ta_tmux::cmd::Tmux;

/// `require_tmux`, the pane checks for this mode, then `migrate_turn_state`.
const INIT: &str = "require_tmux\nensure_agent_ids\nmigrate_turn_state";
/// The in-place check sees this binary in the pane's foreground where bash
/// saw its interpreter, so `$1`, the binary's name, reads as `bash` there.
const INIT_HERE: &str = r#"pane_command() {
  local c
  c="$(tmux display-message -p -t "$1" '#{pane_current_command}' 2>/dev/null)" || return
  if [ "$c" = "$_self_name" ]; then c=bash; fi
  printf '%s\n' "$c"
}
_self_name="$1"
require_tmux
self="${TMUX_PANE:-}"
[ -n "$self" ] || die "--here requires a live tmux shell pane"
verify_resume_shell "$self"
migrate_turn_state"#;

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
        true => sh.call(INIT_HERE, &[&self_name()])?,
        false => sh.call(INIT, &[])?,
    };
    let id = pick::closed(tmux, &a)?;
    let sub_exit = pre.sub_exit.to_string_lossy().into_owned();
    reopen::reopen(tmux, &mut sh, &a, &id, &sub_exit)
}
