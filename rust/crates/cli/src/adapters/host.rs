//! The one shared pane host (M151 T97m): option writes through the Rust
//! registry helpers and lookups through [`super::native`]. Without `TMUX`,
//! or when the core unit declines, a lookup runs its lib.sh function under
//! `set -euo pipefail`, with `$0` as `bin/PROGRAM`, until T97p.

use super::native;
use crate::units::Outcome;
use std::process::{Command, ExitCode, Stdio};
use ta_tmux::panes::{Error, Host, Result};

/// The pane host of the program named in `.0`, such as `tmux-peers`.
pub struct Native(pub &'static str);

impl Native {
    /// `bash -c 'set -euo pipefail; . lib.sh; BODY' bin/PROGRAM`.
    pub(crate) fn command(&self, body: &str) -> Command {
        let mut cmd = Command::new("/bin/bash");
        cmd.arg("-c")
            .arg(format!("set -euo pipefail\n. \"${{0%/*}}/lib.sh\"\n{body}"))
            .arg(crate::fallback::bin_dir().join(self.0));
        cmd
    }

    /// `$(BODY)` with ARGS: stdout without trailing newlines.
    pub(crate) fn call(&self, body: &str, args: &[&str]) -> Result<String> {
        let out = self
            .command(body)
            .args(args)
            .stderr(Stdio::inherit())
            .output()
            .map_err(|_| Error::Fail)?;
        if !out.status.success() {
            return Err(Error::Fail);
        }
        Ok(String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_owned())
    }

    /// The unit's exit: a `die` prints `PROGRAM: MESSAGE`, failures exit 1.
    pub(crate) fn finish(&self, result: Result<()>) -> Outcome {
        match result {
            Ok(()) => Some(ExitCode::SUCCESS),
            Err(e) => {
                if let Error::Die(s) = e {
                    eprintln!("{}: {s}", self.0)
                }
                Some(ExitCode::FAILURE)
            }
        }
    }
}

impl Host for Native {
    fn set(&mut self, p: &str, k: &str, v: Option<&str>) -> Result<()> {
        match v {
            Some(v) => super::agent_set(p, &[k, v]),
            None => super::agent_unset_quiet(p, &[k]),
        }
        .map_err(|_| Error::Fail)
    }
    fn get(&mut self, p: &str, k: &str) -> String {
        match native::registry_get(p, k) {
            Some(got) => got.unwrap_or_default(),
            None => self
                .call(r#"registry get "$@""#, &[p, k])
                .unwrap_or_default(),
        }
    }
    fn ensure_id(&mut self, p: &str) -> Result<()> {
        match native::tmux() {
            Some(t) => native::ensure_id(&t, p).map_err(|()| Error::Fail),
            None => self
                .call(r#"ensure_agent_ids; ensure_agent_id "$1""#, &[p])
                .map(drop),
        }
    }
    fn name_kind(&mut self, p: &str) -> String {
        match native::tmux() {
            Some(t) => native::name_kind(&t, p),
            None => self
                .call(r#"pane_name_kind "$1""#, &[p])
                .unwrap_or_default(),
        }
    }
    fn name_by_id(&mut self, id: &str) -> String {
        match native::tmux() {
            Some(t) => native::name_by_id(&t, id),
            None => self
                .call(r#"agent_name_by_id "$1""#, &[id])
                .unwrap_or_default(),
        }
    }
    fn pause(&mut self) {
        native::pause()
    }
}
