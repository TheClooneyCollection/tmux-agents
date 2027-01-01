//! The production [`Notes`] on the shared host: the statusline's pane on
//! `TMUX`'s server, the identity records and the environment's state root.

use crate::adapters::{sessions_dir, Real};
use std::{env, ffi::OsStr, process::Stdio};
use ta_store::{identity, notes, paths::Paths};
use ta_tmux::ports::{Code, Notes};

pub(super) const PROGRAM: &str = "tmux-notes";

pub(super) type Live<'a> = crate::adapters::live::Live<'a>;

impl Notes for Live<'_> {
    fn pane_id(&self) -> Option<Vec<u8>> {
        let pane = env::var_os("TMUX_PANE").unwrap_or_default();
        let tmux = env::var_os("TMUX").unwrap_or_default();
        if pane.is_empty() || tmux.is_empty() {
            return None;
        }
        let output = ta_tmux::cmd::command()
            .args([OsStr::new("display-message"), "-p".as_ref(), "-t".as_ref()])
            .arg(&pane)
            .arg("#{@agent_id}")
            .stdin(Stdio::inherit())
            .stderr(Stdio::null())
            .output();
        output.ok().filter(|o| o.status.success()).map(|o| o.stdout)
    }
    fn act_as(&mut self, from: &str) {
        self.p.env.from_pane = from.into();
    }
    fn claim(&mut self, pane: &str) -> Code<String> {
        let mut tmux = Real(self.p.tmux);
        match identity::ensure_agent_id(&mut tmux, &sessions_dir(), pane.as_bytes(), "", false) {
            Ok(Some(id)) => Ok(id),
            Ok(None) => Err(1),
            Err(e) => {
                eprintln!("{e}");
                Err(e.raw_os_error().map_or(255, |c| c as u8))
            }
        }
    }
    fn paths(&self) -> Paths {
        Paths::from_env()
    }
    fn now(&self) -> f64 {
        notes::now()
    }
}
