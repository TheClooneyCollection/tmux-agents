//! `agents_module UNIT` (M151 T97m, T97s, T97w1): the binary that runs a
//! module unit as a child process.

use std::env;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;

/// `$_rust_bin`: `TMUX_AGENTS_RS` when it names an executable file, else
/// this binary.
pub(crate) fn rust_bin() -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let bin = env::var_os("TMUX_AGENTS_RS").filter(|b| !b.is_empty());
    let bin = bin.map(PathBuf::from);
    let meta = bin.as_ref().and_then(|b| b.metadata().ok());
    match bin {
        Some(bin) if meta.is_some_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0) => {
            bin
        }
        _ => ta_core::exe::current(),
    }
}

/// `agents_module UNIT` (`_agents_argv`): `$_rust_bin __unit UNIT`.
pub(crate) fn agents_module(unit: &str) -> Command {
    let mut cmd = Command::new(rust_bin());
    cmd.args(ta_core::exe::unit_words(&[unit]));
    cmd
}

/// `"$here/SCRIPT"` as words for a line tmux runs later: this binary's
/// UNIT, or the test stub named SCRIPT.
pub(crate) fn launcher(unit: &str, script: &str) -> Vec<OsString> {
    ta_core::exe::words(script, &[unit])
}
