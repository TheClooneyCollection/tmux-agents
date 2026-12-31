//! A fake [`PickerList`]: environment, rows and outputs in memory.
use std::{collections::HashMap, io, process::ExitCode};
use ta_tmux::{
    panes::{Error, Result},
    ports::PickerList,
};

pub struct ListWorld {
    pub env: HashMap<String, String>,
    pub in_tmux: bool,
    pub ids_ok: bool,
    /// The builder's rows and whether it succeeded.
    pub rows: Vec<u8>,
    pub built: bool,
    /// Whether writing the select file works.
    pub writable: bool,
    /// Every effect: `ids`, `rows MODE SCOPE CLIENT`, `write PATH TEXT`,
    /// `tmux ...`.
    pub log: Vec<String>,
    pub out: Vec<u8>,
}

impl Default for ListWorld {
    fn default() -> Self {
        Self {
            env: HashMap::new(),
            in_tmux: true,
            ids_ok: true,
            rows: Vec::new(),
            built: true,
            writable: true,
            log: Vec::new(),
            out: Vec::new(),
        }
    }
}

impl ListWorld {
    pub fn set(&mut self, key: &str, value: &str) {
        self.env.insert(key.into(), value.into());
    }
}

impl PickerList for ListWorld {
    fn var(&self, key: &str) -> String {
        self.env.get(key).cloned().unwrap_or_default()
    }
    fn require(&self) -> Result<()> {
        if self.in_tmux {
            Ok(())
        } else {
            Err(Error::Die("not inside tmux".into()))
        }
    }
    fn ensure_ids(&mut self) -> Result<()> {
        self.log.push("ids".into());
        if self.ids_ok {
            Ok(())
        } else {
            Err(Error::Fail)
        }
    }
    fn rows(&mut self, mode: &str, scope: &str, client: &str) -> (Vec<u8>, ExitCode) {
        self.log.push(format!("rows {mode} {scope} {client}"));
        let code = if self.built {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
        (self.rows.clone(), code)
    }
    fn write(&mut self, path: &str, text: &str) -> io::Result<()> {
        self.log.push(format!("write {path} {text:?}"));
        if self.writable {
            Ok(())
        } else {
            Err(io::ErrorKind::PermissionDenied.into())
        }
    }
    fn out(&mut self, bytes: &[u8]) {
        self.out.extend_from_slice(bytes);
    }
    fn tmux(&mut self, args: &[&str]) -> Result<String> {
        self.log.push(format!("tmux {}", args.join(" ")));
        Ok(String::new())
    }
    fn viewer(&self) -> String {
        "'/bin/tmux-agents'".into()
    }
}
