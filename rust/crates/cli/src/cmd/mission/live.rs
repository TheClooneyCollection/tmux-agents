//! The production [`Mission`] on the shared host: `$PWD`'s mission
//! directory, tmux settings and panes, and `tmux-ask`.
use super::{dispatch, limit, mission_directory, now, registration, PENDING};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicI32;
use ta_core::mission::cli::{Args, Result};
use ta_tmux::ports::Mission;

pub type Live<'a> = crate::adapters::live::Live<'a>;

impl Mission for Live<'_> {
    fn directory(&self) -> io::Result<PathBuf> {
        mission_directory(None)
    }
    fn now(&self) -> String {
        now().unwrap_or_default()
    }
    fn limit(&self) -> String {
        limit()
    }
    fn registration(&self) -> HashMap<String, String> {
        registration()
    }
    fn self_id(&self) -> String {
        std::env::var("TMUX_AGENTS_ID").unwrap_or_default()
    }
    fn notify(&mut self, author: &str, mode: &str, peer: &str, text: &str) -> io::Result<bool> {
        let mut ask = crate::self_exe::self_exe("tmux-ask");
        ask.args(["--from", author, mode, peer, text]);
        let status = ask.env("TMUX_ASK_SKIP_AUTO_LOG", "1").status();
        status.map(|s| s.success())
    }
    fn text(&mut self, a: &Args) -> Result<String> {
        dispatch::text(a)
    }
    fn send(&mut self, dir: &Path, a: &Args, author: &str, body: &str) -> Result<()> {
        dispatch::send(dir, &PENDING, a, author, body)
    }
    fn pending(&self) -> &AtomicI32 {
        &PENDING
    }
}
