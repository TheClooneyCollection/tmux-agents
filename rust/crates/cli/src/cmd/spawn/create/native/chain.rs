//! The chain helpers the spawn create and resume paths called through
//! bash, in Rust: `chain_profile_find_root`, `chain_profile_lookup` and
//! `chain_roles_resolve ROLE` with the accounts `resolve_legacy_owner_role`
//! puts in place. Each snapshot is plain `tmux`, which finds its server
//! through `TMUX` as the shell code does.

use super::super::{die, known, Fail};
use crate::cmd::chain_profile::{lookup as decode, read_records, Scope};
use std::env;
use std::ffi::{OsStr, OsString};
use std::process::{Command, Stdio};
use ta_core::config::active::Active;
use ta_core::roles::{self, Resolved};
use ta_tmux::options;

const PANES: &str = "#{pane_id}\t#{@agent}\t#{@role}\t#{@parent}\t#{pane_current_command}\t\
#{@state}\t#{@state_since}\t#{@perm_since}\t#{@msg_waiting_since}\t#{pane_dead}\t#{@tracked}\t\
#{@shell}\t#{@peers}\t#{@agent_id}";

/// A chain root's stable ID and its `chain_active` blob, empty without one.
pub type Root = (Vec<u8>, Vec<u8>);

/// `chain_profile_snapshot`, then `f` over its scope; `Err` when the
/// snapshot or `f` failed, its message already printed.
fn scoped<T>(f: impl FnOnce(&Scope) -> Result<T, ()>) -> Result<T, ()> {
    let mut tmux = Command::new("tmux");
    tmux.args(["list-panes", "-a", "-F", PANES]);
    let out = tmux.stderr(Stdio::inherit()).output().map_err(drop)?;
    if !out.status.success() {
        return Err(());
    }
    let records = read_records(&out.stdout)?;
    f(&Scope::new(&out.stdout, &records))
}

/// `chain_profile_find_root PANE`.
pub fn find_root(pane: &str) -> Result<Root, ()> {
    scoped(|scope| {
        let root = scope.find_root(pane.as_bytes());
        Ok(root.map_or_else(Root::default, |r| (r.id, r.blob)))
    })
}

/// `chain_profile_lookup OWNER`: the root and its decoded profile, if any.
pub fn lookup(owner: &str) -> Result<(Root, Option<Active>), ()> {
    scoped(|scope| {
        let (root, active) = decode(scope, owner.as_bytes())?;
        Ok((root.map_or_else(Root::default, |r| (r.id, r.blob)), active))
    })
}

/// Run `f` with `TMUX_AGENTS_CODEX_HOMES` set to `value`, as bash's
/// `local` does, then put the variable back.
fn with_homes<T>(value: Option<&OsStr>, f: impl FnOnce() -> T) -> T {
    const KEY: &str = ta_core::codex_homes::ENV;
    let saved = env::var_os(KEY);
    if let Some(value) = value {
        env::set_var(KEY, value);
    }
    let out = f();
    match saved {
        Some(saved) => env::set_var(KEY, saved),
        None => env::remove_var(KEY),
    }
    out
}

/// `chain_roles_resolve ROLE` with Codex preferences already loaded, its
/// accounts resolved under `homes` when given: the row and the accounts.
pub fn resolve_role(role: &str, homes: Option<&OsStr>) -> Result<(Resolved, OsString), Fail> {
    with_homes(homes, || {
        let mut settings = options::settings(None);
        let homes = options::codex_homes(None, &mut settings);
        let read = |key: &str| env::var_os(key);
        let none = roles::Overrides::new();
        let check = |agent: &OsStr| known(agent, &homes);
        let rows = roles::resolve(&[role], &none, read, &mut settings, check).or_else(die)?;
        match rows.into_values().next() {
            Some(row) => Ok((row, homes)),
            None => Err(1),
        }
    })
}
