//! The units the launcher runs as child processes.
use super::*;

/// `agents_module UNIT`. `list-build` is the launcher's direct
/// `$_rust_bin __unit list-build`, which no unit selection gates.
pub(in crate::cmd::agents) fn command(unit: &str) -> Command {
    if unit != "list-build" {
        return crate::adapters::module::agents_module(unit);
    }
    // Internal units have no command name: the binary itself, behind `__unit`.
    let mut cmd = Command::new(ta_core::exe::current());
    cmd.args(ta_core::exe::unit_words(&[unit]));
    cmd
}

pub(super) fn capture(cmd: &mut Command) -> Result<String> {
    let out = cmd
        .stderr(Stdio::inherit())
        .output()
        .map_err(|_| Error::Fail)?;
    if !out.status.success() {
        return Err(Error::Fail);
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .trim_end_matches('\n')
        .into())
}
