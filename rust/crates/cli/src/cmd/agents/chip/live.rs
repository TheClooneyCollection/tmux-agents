//! The production [`Chip`] on the shared host: tmux options and panes, and
//! the clock.
use super::now;
use std::process::Stdio;
use ta_core::settings::Settings;
use ta_tmux::{
    cmd::Tmux,
    options,
    panes::{Error, Result},
    ports::Chip,
};

type Live<'a, S> = crate::adapters::live::Live<'a, &'a mut S>;

/// F over the chip's world on the default server, reading SETTINGS.
pub(super) fn with<F: FnMut() -> Vec<u8>, T>(
    settings: &mut Settings<F>,
    f: impl FnOnce(&mut dyn Chip) -> T,
) -> T {
    let tmux = Tmux::plain();
    f(&mut Live::new(&tmux, "tmux-agents", "", settings))
}

impl<F: FnMut() -> Vec<u8>> Chip for Live<'_, Settings<F>> {
    fn setting(&mut self, env: &str, option: &str, default: &str) -> String {
        let value = options::get(self.x, env, option, default);
        value.to_string_lossy().into_owned()
    }
    fn now(&self) -> u64 {
        now()
    }
    fn spin(&self) -> String {
        std::env::var("CHIP_SPIN").unwrap_or_default()
    }
    fn panes(&mut self, format: &str) -> Result<Vec<u8>> {
        let mut cmd = self.p.tmux.command();
        cmd.args(["list-panes", "-a", "-F", format])
            .stderr(Stdio::inherit());
        let o = cmd.output().map_err(|_| Error::Fail)?;
        match o.status.success() {
            true => Ok(o.stdout),
            false => Err(Error::Fail),
        }
    }
}
