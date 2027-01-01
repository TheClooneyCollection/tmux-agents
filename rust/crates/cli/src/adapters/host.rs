//! The one shared pane host (M151 T97m): option writes through the Rust
//! registry helpers, lookups through [`super::native`] and the lifecycle
//! hooks `tmux-rename`, `tmux-dismiss` and the launcher share.

use super::native;
use crate::units::Outcome;
use std::path::PathBuf;
use std::process::ExitCode;
use ta_tmux::cmd::Tmux;
use ta_tmux::lifecycle::Hooks;
use ta_tmux::panes::{Env, Error, Host, Panes, Result};

/// The pane host of the program named in `.0`, such as `tmux-peers`.
#[derive(Clone, Copy)]
pub struct Native(pub &'static str);

impl Native {
    /// The pane helpers on `tmux` as this program, acting as `from` when set.
    pub(crate) fn panes<'a>(self, tmux: &'a Tmux, from: &str) -> Panes<'a, Native> {
        Panes::new(tmux, self, Env::from_env(self.0, from))
    }
    /// `f` on the caller's server, ended as [`Native::finish`] does.
    pub(crate) fn run(
        self,
        from: &str,
        f: impl FnOnce(&mut Panes<Native>) -> Result<()>,
    ) -> Outcome {
        let tmux = native::tmux();
        self.finish(f(&mut self.panes(&tmux, from)))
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
        native::registry_get(p, k)
    }
    fn ensure_id(&mut self, p: &str) -> Result<()> {
        native::ensure_id(&native::tmux(), p).map_err(|()| Error::Fail)
    }
    fn name_kind(&mut self, p: &str) -> String {
        native::name_kind(&native::tmux(), p)
    }
    fn name_by_id(&mut self, id: &str) -> String {
        native::name_by_id(&native::tmux(), id)
    }
    fn pause(&mut self) {
        native::pause()
    }
}

impl Hooks for Native {
    fn sessions_dir(&self) -> PathBuf {
        super::sessions_dir()
    }
    fn save_work(&mut self, pane: &str) -> Result<()> {
        super::save_work(pane).map_err(|_| Error::Fail)
    }
    fn registry_sync(&mut self) -> Result<()> {
        super::registry_sync().map_err(|_| Error::Fail)
    }
    fn migrate_ids_locked(&mut self) -> Result<()> {
        let t = native::tmux();
        ta_store::identity::migrate_agent_ids_locked(
            &mut super::Real(&t),
            &self.sessions_dir(),
            None,
        )
        .map_err(|e| {
            eprintln!("{e}");
            Error::Fail
        })
    }
    fn ensure_id_locked(&mut self, pane: &str) -> Result<String> {
        let t = native::tmux();
        ta_store::identity::ensure_agent_id_locked(
            &mut super::Real(&t),
            &self.sessions_dir(),
            pane.as_bytes(),
            "",
            false,
        )
        .ok_or(Error::Fail)
    }
    fn record_set(&mut self, aid: &str, key: &str, value: &str) -> Result<()> {
        super::record_set(aid, key.as_bytes(), value.as_bytes()).map_err(|_| Error::Fail)
    }
    fn notice(&mut self, pane: &str, text: &str) -> Result<()> {
        // `"$ask" --system-notice`: the tmux-ask launcher's unit selection.
        let argv = super::module::launcher("ask", "tmux-ask");
        if std::process::Command::new(&argv[0])
            .args(&argv[1..])
            .args(["--system-notice", pane, text])
            .status()
            .is_ok_and(|s| s.success())
        {
            Ok(())
        } else {
            Err(Error::Fail)
        }
    }
    fn codex_home(&mut self, kind: &str) -> bool {
        let t = Some(native::tmux());
        let homes =
            ta_tmux::options::codex_homes(t.as_ref(), &mut ta_tmux::options::settings(t.as_ref()));
        ta_core::codex_homes::home_for(&homes, kind.as_ref()).is_some()
    }
}
