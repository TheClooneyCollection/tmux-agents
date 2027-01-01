//! The picker listing's part of the fake world: the environment, the
//! built rows and the select file. Effects are call lines:
//! `ensure_ids`, `rows MODE SCOPE CLIENT`, `write PATH TEXT`, `tmux ...`.
use crate::World;
use std::{collections::HashMap, io, process::ExitCode};
use ta_tmux::ports::PickerList;

pub struct ListState {
    pub env: HashMap<String, String>,
    /// The builder's rows and whether it succeeded.
    pub rows: Vec<u8>,
    pub built: bool,
    /// Whether writing the select file works.
    pub writable: bool,
}

impl Default for ListState {
    fn default() -> Self {
        Self {
            env: HashMap::new(),
            rows: Vec::new(),
            built: true,
            writable: true,
        }
    }
}
pub type ListWorld = World<ListState>;

/// Viewer `/opt/my bin/tmux-agents`.
pub fn list_world() -> ListWorld {
    ListWorld {
        viewer: vec!["/opt/my bin/tmux-agents".into()],
        ..ListWorld::default()
    }
}

impl ListWorld {
    pub fn var_set(&mut self, key: &str, value: &str) {
        self.env.insert(key.into(), value.into());
    }
}

impl PickerList for ListWorld {
    fn var(&self, key: &str) -> String {
        self.env.get(key).cloned().unwrap_or_default()
    }
    fn rows(&mut self, mode: &str, scope: &str, client: &str) -> (Vec<u8>, ExitCode) {
        self.log(format!("rows {mode} {scope} {client}"));
        let code = match self.built {
            true => ExitCode::SUCCESS,
            false => ExitCode::FAILURE,
        };
        (self.rows.clone(), code)
    }
    fn write(&mut self, path: &str, text: &str) -> io::Result<()> {
        self.log(format!("write {path} {text:?}"));
        match self.writable {
            true => Ok(()),
            false => Err(io::ErrorKind::PermissionDenied.into()),
        }
    }
}
