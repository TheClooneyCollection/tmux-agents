//! A fake [`Chip`]: settings, clock and pane rows in memory.
use std::collections::HashMap;
use ta_tmux::{
    panes::{Error, Result},
    ports::Chip,
};

pub struct ChipWorld {
    /// Settings by option name; unset ones answer their default.
    pub settings: HashMap<String, String>,
    pub now: u64,
    pub spin: String,
    /// `list-panes` rows for the chip format, one per line.
    pub panes: Result<String>,
    /// The `list-panes` answer for `--status`.
    pub status_panes: Result<String>,
    /// `show-options -gv status`.
    pub status_lines: String,
    /// Every tmux effect (`run-shell ...`) in order.
    pub log: Vec<String>,
}

impl Default for ChipWorld {
    fn default() -> Self {
        Self {
            settings: HashMap::new(),
            now: 1000,
            spin: "SPIN".into(),
            panes: Ok(String::new()),
            status_panes: Ok(String::new()),
            status_lines: "on".into(),
            log: Vec::new(),
        }
    }
}

fn copy(r: &Result<String>) -> Result<String> {
    match r {
        Ok(s) => Ok(s.clone()),
        Err(_) => Err(Error::Fail),
    }
}

impl Chip for ChipWorld {
    fn setting(&mut self, _env: &str, option: &str, default: &str) -> String {
        self.settings
            .get(option)
            .cloned()
            .unwrap_or_else(|| default.into())
    }
    fn now(&self) -> u64 {
        self.now
    }
    fn spin(&self) -> String {
        self.spin.clone()
    }
    fn panes(&mut self, _format: &str) -> Result<Vec<u8>> {
        copy(&self.panes).map(String::into_bytes)
    }
    fn tmux(&mut self, args: &[&str]) -> Result<String> {
        match args {
            ["list-panes", ..] => copy(&self.status_panes),
            ["show-options", "-gv", "status"] => Ok(self.status_lines.clone()),
            _ => {
                self.log.push(args.join(" "));
                Ok(String::new())
            }
        }
    }
    fn agents_line(&self) -> String {
        "'/bin/tmux-agents'".into()
    }
}
