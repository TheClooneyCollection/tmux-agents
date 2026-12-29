//! The `lib.sh` helpers the create path still calls, run the way
//! `bin/tmux-spawn` runs them: `$0` is the script, so `die` says
//! `tmux-spawn:`, and the caller's `codex_homes` and loaded Codex
//! preferences carry over between calls.

use super::Fail;
use crate::fallback::bin_dir;
use std::env;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use ta_core::roles::ENV_ROLES;

pub struct Shell {
    script: PathBuf,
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

const PRELUDE: &str = r#"unset _codex_preferences_loaded
settings_get MAX_DEPTH TMUX_AGENTS_MAX_DEPTH @tmux_agents_max_depth 2
load_codex_preferences
resolve_codex_homes codex_homes
settings_get sub_exit TMUX_AGENTS_SUB_EXIT @tmux_agents_sub_exit shell
settings_get name_format TMUX_AGENTS_NAME_FORMAT @tmux_agents_name_format prefixed
printf '%s\0%s\0%s\0%s\0' "$MAX_DEPTH" "$codex_homes" "$sub_exit" "$name_format"
chain_env_dump"#;

/// Print every chain override as `=VALUE` or, when unset, nothing, each
/// NUL-terminated, in `CHAIN_ENV_ROLES` order.
const DUMP: &str = r#"chain_env_dump() {
  local r k
  for r in "${CHAIN_ENV_ROLES[@]}"; do
    for k in "TMUX_AGENTS_CHAIN_$r" "TMUX_AGENTS_CHAIN_${r}_ARGS"; do
      if [ "${!k+x}" = x ]; then printf '=%s\0' "${!k}"; else printf '\0'; fi
    done
  done
}"#;

fn chain_keys() -> Vec<String> {
    let keys = ENV_ROLES.iter().flat_map(|r| {
        let key = format!("TMUX_AGENTS_CHAIN_{r}");
        [key.clone(), format!("{key}_ARGS")]
    });
    keys.collect()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

impl Shell {
    pub fn new() -> Self {
        let bin = absolute(bin_dir());
        let script = env::var_os("TMUX_AGENTS_RUST_SCRIPT")
            .map(PathBuf::from)
            .unwrap_or_else(|| bin.join("tmux-spawn"));
        Self {
            script,
            bin,
            homes: OsString::new(),
        }
    }

    pub fn bin(&self) -> &PathBuf {
        &self.bin
    }

    fn command(&self, body: &str, args: &[&OsStr]) -> Command {
        let mut cmd = Command::new("/bin/bash");
        let program = format!(
            "set -euo pipefail\n. \"$1/lib.sh\"\n. \"$1/tmux-agents-chain-profile.sh\"\n\
             _codex_preferences_loaded=1\ncodex_homes=\"$2\"\nshift 2\n{DUMP}\n{body}"
        );
        cmd.arg("-c").arg(program).arg(&self.script).arg(&self.bin);
        cmd.arg(&self.homes).args(args).stdin(Stdio::null());
        cmd
    }

    /// Run `body` and return its raw stdout; a failure is its exit status,
    /// with whatever it printed on stderr already shown.
    pub fn raw(&self, body: &str, args: &[&OsStr]) -> Result<Vec<u8>, Fail> {
        let out = self.command(body, args).stderr(Stdio::inherit()).output();
        let out = out.map_err(|_| 127u8)?;
        match out.status.code() {
            Some(0) => Ok(out.stdout),
            code => Err(code.map_or(1, |c| c as u8)),
        }
    }

    /// `body` as a plain command: stdout stays ours.
    pub fn pass(&self, body: &str, args: &[&OsStr]) -> Result<(), Fail> {
        let _ = std::io::Write::flush(&mut std::io::stdout());
        let status = self.command(body, args).status().map_err(|_| 127u8)?;
        match status.code() {
            Some(0) => Ok(()),
            code => Err(code.map_or(1, |c| c as u8)),
        }
    }

    /// `$(body)`: stdout without its trailing newlines.
    pub fn call(&self, body: &str, args: &[&OsStr]) -> Result<String, Fail> {
        let out = self.raw(body, args)?;
        Ok(text(&out).trim_end_matches('\n').to_owned())
    }

    /// The script's top level: depth limit, Codex preferences, accounts and
    /// the settings read later. The chain overrides the preferences leave
    /// become this process's environment, as bash exports them.
    pub fn prelude(&mut self) -> Result<Prelude, Fail> {
        let out = self.raw(PRELUDE, &[])?;
        let mut fields = out.split(|&b| b == 0);
        let mut next = || fields.next().unwrap_or_default().to_vec();
        let (max_depth, homes, sub_exit, format) = (next(), next(), next(), next());
        for key in chain_keys() {
            apply(&key, &next());
        }
        self.homes = OsString::from_vec(homes);
        Ok(Prelude {
            max_depth: text(&max_depth),
            sub_exit: OsString::from_vec(sub_exit),
            name_format: text(&format),
        })
    }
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

/// One dumped override: `=VALUE` exports, an empty field unsets.
fn apply(key: &str, field: &[u8]) {
    match field.strip_prefix(b"=") {
        Some(value) => env::set_var(key, OsStr::from_bytes(value)),
        None => env::remove_var(key),
    }
}

/// Unset every chain override, as the cross-chain `--for` path does.
pub fn clear_chain_env() {
    for key in chain_keys() {
        env::remove_var(key);
    }
}
