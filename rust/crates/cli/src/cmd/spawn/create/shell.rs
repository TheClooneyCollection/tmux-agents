//! The script-level state the create path carries between steps, as
//! `bin/tmux-spawn` keeps it: the script directory, the caller's
//! `codex_homes`, and the settings and Codex preferences its top level
//! reads before parsing.

use super::{die, Fail};
use crate::fallback::bin_dir;
use std::env;
use std::ffi::OsString;
use std::path::PathBuf;
use ta_core::roles::{codex_preferences, ENV_ROLES};
use ta_store::identity::record_get;
use ta_tmux::cmd::Tmux;
use ta_tmux::options;

pub struct Shell {
    bin: PathBuf,
    /// The bash global `codex_homes` each call starts with.
    pub homes: OsString,
}

/// The settings read before parsing, as the script's top level reads them.
pub struct Prelude {
    pub max_depth: String,
    pub sub_exit: OsString,
    pub name_format: String,
}

fn chain_keys() -> Vec<String> {
    let keys = ENV_ROLES.iter().flat_map(|r| {
        let key = format!("TMUX_AGENTS_CHAIN_{r}");
        [key.clone(), format!("{key}_ARGS")]
    });
    keys.collect()
}

impl Shell {
    pub fn new() -> Self {
        Self {
            bin: absolute(bin_dir()),
            homes: OsString::new(),
        }
    }

    pub fn bin(&self) -> &PathBuf {
        &self.bin
    }

    /// The script's top level: depth limit, Codex preferences, accounts and
    /// the settings read later, from one settings snapshot. The chain
    /// overrides the preferences pin become this process's environment.
    pub fn prelude(&mut self) -> Result<Prelude, Fail> {
        let mut s = options::settings(None);
        let max_depth = options::get(
            &mut s,
            "TMUX_AGENTS_MAX_DEPTH",
            "@tmux_agents_max_depth",
            "2",
        );
        if let Ok(tmux) = Tmux::from_env() {
            load_codex_preferences(&tmux)?;
        }
        self.homes = options::codex_homes(None, &mut s);
        let sub_exit = options::get(
            &mut s,
            "TMUX_AGENTS_SUB_EXIT",
            "@tmux_agents_sub_exit",
            "shell",
        );
        let format = options::get(
            &mut s,
            "TMUX_AGENTS_NAME_FORMAT",
            "@tmux_agents_name_format",
            "prefixed",
        );
        Ok(Prelude {
            max_depth: max_depth.to_string_lossy().into_owned(),
            sub_exit,
            name_format: format.to_string_lossy().into_owned(),
        })
    }
}

/// `load_codex_preferences` on its first call: a trusted pane's record
/// pins the role variables, or a legacy Codex drops them.
fn load_codex_preferences(tmux: &Tmux) -> Result<(), Fail> {
    let Some(id) = crate::cmd::chain_profile::trusted(tmux) else {
        return Ok(());
    };
    let dir = crate::adapters::sessions_dir();
    let get = |key: &[u8]| record_get(&dir, &id, key).unwrap_or_default();
    let (snapshot, kind) = (get(b"codex_preferences"), get(b"kind"));
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let changes = codex_preferences(&text(&snapshot), &text(&kind)).or_else(die)?;
    for (key, value) in changes.unwrap_or_default() {
        match value {
            Some(value) => env::set_var(key, value),
            None => env::remove_var(key),
        }
    }
    Ok(())
}

/// `cd "$(dirname "$0")" && pwd`: a relative script directory under the
/// logical working directory.
fn absolute(dir: PathBuf) -> PathBuf {
    if dir.is_absolute() {
        return dir;
    }
    let pwd = env::var_os("PWD")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    let base = pwd.or_else(|| env::current_dir().ok()).unwrap_or_default();
    base.join(dir).components().collect()
}

/// Unset every chain override, as the cross-chain `--for` path does.
pub fn clear_chain_env() {
    for key in chain_keys() {
        env::remove_var(key);
    }
}
