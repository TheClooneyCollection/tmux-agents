//! The units the launcher runs as child processes.
use super::*;

/// `agents_module UNIT`.
pub(in crate::cmd::agents) fn command(unit: &str) -> Command {
    crate::adapters::module::agents_module(unit)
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
