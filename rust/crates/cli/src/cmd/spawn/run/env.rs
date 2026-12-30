//! The launch-only values the parent forwards privately as `TMUX_SPAWN_*`,
//! moved to their public names the way `bin/tmux-spawn --run` exports them.

use std::env;
use std::ffi::{OsStr, OsString};
use ta_core::launch::{launch_env_snapshot, EnvChange};
use ta_core::roles::ENV_ROLES;

/// `${NAME+x}` and the value, then `unset NAME`.
pub fn take(name: &str) -> Option<OsString> {
    let value = env::var_os(name);
    env::remove_var(name);
    value
}

/// `launch_env_snapshot` of this process's environment.
pub fn snapshot() -> Vec<EnvChange> {
    launch_env_snapshot(|k| env::var_os(k))
}

/// `launch_env_restore`, or the built launch environment: present values
/// are exported, absent ones unset, in order.
pub fn apply(changes: &[EnvChange]) {
    for (key, value) in changes {
        match value {
            Some(value) => env::set_var(key, value),
            None => env::remove_var(key),
        }
    }
}

/// One chain override: an `_ARGS` value forwarded without its presence
/// marker means the override was absent, so it is unset.
fn chain(role: &str, suffix: &str) {
    let forwarded = format!("TMUX_SPAWN_CHAIN_{role}{suffix}");
    let presence = take(&format!("{forwarded}_PRESENT"));
    let Some(value) = take(&forwarded) else {
        return;
    };
    let public = format!("TMUX_AGENTS_CHAIN_{role}{suffix}");
    if suffix == "_ARGS" && presence.as_deref() != Some(OsStr::new("x")) {
        env::remove_var(public);
    } else {
        env::set_var(public, value);
    }
}

/// Depth, chain overrides, `PATH`, the stub directory and the auto setting.
pub fn forward() {
    let depth = take("TMUX_SPAWN_DEPTH").filter(|d| !d.is_empty());
    env::set_var("TMUX_AGENTS_DEPTH", depth.unwrap_or_else(|| "0".into()));
    for role in ENV_ROLES {
        chain(role, "");
        chain(role, "_ARGS");
    }
    if let Some(path) = take("TMUX_SPAWN_PATH") {
        env::set_var("PATH", path);
    }
    if let Some(bin) = take("TMUX_SPAWN_LAUNCH_BIN") {
        env::set_var("TMUX_SPAWN_BIN", bin);
    }
    if let Some(auto) = take("TMUX_SPAWN_AUTO") {
        env::set_var("TMUX_AGENTS_SUB_AUTO", auto);
    }
}
