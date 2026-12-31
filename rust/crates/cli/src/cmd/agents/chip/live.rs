//! The production [`Chip`]: tmux options and panes, the clock and this binary.
use super::{line, now, tm};
use std::process::Stdio;
use ta_core::settings::Settings;
use ta_tmux::{
    options,
    panes::{Error, Result},
    ports::Chip,
};

pub(super) struct Live<'a, F: FnMut() -> Vec<u8>>(pub &'a mut Settings<F>);

impl<F: FnMut() -> Vec<u8>> Chip for Live<'_, F> {
    fn setting(&mut self, env: &str, option: &str, default: &str) -> String {
        options::get(self.0, env, option, default)
            .to_string_lossy()
            .into_owned()
    }
    fn now(&self) -> u64 {
        now()
    }
    fn spin(&self) -> String {
        std::env::var("CHIP_SPIN").unwrap_or_default()
    }
    fn panes(&mut self, format: &str) -> Result<Vec<u8>> {
        let o = ta_tmux::cmd::command()
            .args(["list-panes", "-a", "-F", format])
            .stderr(Stdio::inherit())
            .output()
            .map_err(|_| Error::Fail)?;
        if !o.status.success() {
            return Err(Error::Fail);
        }
        Ok(o.stdout)
    }
    fn tmux(&mut self, args: &[&str]) -> Result<String> {
        tm(args)
    }
    fn agents_line(&self) -> String {
        line("tmux-agents")
    }
}
