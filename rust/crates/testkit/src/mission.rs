//! `tmux-agents mission`'s part of the fake world over a real mission
//! directory: a fixed clock, live agents, notifications and `send`.
use crate::World;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicI32;
use ta_core::mission::cli::{Args, Result};
use ta_tmux::ports::Mission;

#[derive(Default)]
pub struct MissionState {
    pub dir: PathBuf,
    pub now: String,
    pub limit: String,
    pub live: HashMap<String, String>,
    pub self_id: String,
    pub notify_ok: bool,
    pub notified: Vec<String>,
    /// stdin for `send` without a text argument.
    pub stdin: Option<String>,
    pub sent: Vec<String>,
    pub flag: AtomicI32,
}
pub type MissionWorld = World<MissionState>;

impl MissionWorld {
    /// Trusted pane `%0` named `tester`, the mission directory DIR.
    pub fn new(dir: &Path) -> Self {
        let x = MissionState {
            dir: dir.to_owned(),
            now: "100".into(),
            limit: "5".into(),
            notify_ok: true,
            ..MissionState::default()
        };
        let mut w = Self {
            caller: "%0".into(),
            trusted: true,
            x,
            ..Self::default()
        };
        w.set("%0", "@agent", "tester");
        w
    }
    /// The output so far, emptied.
    pub fn take(&mut self) -> String {
        std::mem::take(&mut self.out)
    }
}

impl Mission for MissionWorld {
    fn directory(&self) -> io::Result<PathBuf> {
        std::fs::create_dir_all(&self.dir)?;
        Ok(self.dir.clone())
    }
    fn now(&self) -> String {
        self.now.clone()
    }
    fn limit(&self) -> String {
        self.limit.clone()
    }
    fn registration(&self) -> HashMap<String, String> {
        self.live.clone()
    }
    fn self_id(&self) -> String {
        self.self_id.clone()
    }
    fn notify(&mut self, author: &str, mode: &str, peer: &str, text: &str) -> io::Result<bool> {
        self.notified.push(format!("{author} {mode} {peer} {text}"));
        Ok(self.notify_ok)
    }
    fn text(&mut self, a: &Args) -> Result<String> {
        let text = a.args.get(1).map(|t| t.to_string()).or(self.stdin.clone());
        text.ok_or_else(|| "supply text as an argument or on stdin".into())
    }
    fn send(&mut self, _: &Path, a: &Args, author: &str, body: &str) -> Result<()> {
        self.sent.push(format!("{} {author} {body}", a.args[0]));
        Ok(())
    }
    fn pending(&self) -> &AtomicI32 {
        &self.flag
    }
}
