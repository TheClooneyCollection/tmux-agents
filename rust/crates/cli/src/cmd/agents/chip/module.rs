//! Keep mixed selections on the launcher path. Modules follow
//! `agents_module`'s unit selection, with the script directory passed.
use super::*;

pub(in crate::cmd::agents) use crate::adapters::module::selected;

/// `agents_module UNIT`. `list-build` is the launcher's direct
/// `$_rust_bin list-build`, which no unit selection gates.
pub(in crate::cmd::agents) fn command(unit: &str) -> Command {
    if unit != "list-build" {
        return crate::adapters::module::agents_module(unit);
    }
    let mut cmd = Command::new(env::current_exe().expect("resolve tmux-agents-rs"));
    cmd.arg(unit)
        .env_remove("TMUX_AGENTS_RUST_SCRIPT")
        .env("TMUX_AGENTS_RUST_DIR", here());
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
