//! A `tmux-agents mission` world over a real mission directory: a fixed
//! clock, caller and live agents, recorded notifications and output.
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicI32;
use ta_core::mission::cli::{Args, Result};
use ta_tmux::{panes, ports::Mission};

pub struct MissionWorld {
    pub dir: PathBuf,
    /// The calling pane's name, or the refusal.
    pub caller: std::result::Result<String, String>,
    pub now: String,
    pub limit: String,
    pub live: HashMap<String, String>,
    pub agent_id: String,
    pub notify_ok: bool,
    pub notified: Vec<String>,
    /// stdin for `send` without a text argument.
    pub stdin: Option<String>,
    pub sent: Vec<String>,
    pub out: Vec<u8>,
    pub flag: AtomicI32,
}

impl MissionWorld {
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
            caller: Ok("tester".into()),
            now: "100".into(),
            limit: "5".into(),
            live: HashMap::new(),
            agent_id: String::new(),
            notify_ok: true,
            notified: Vec::new(),
            stdin: None,
            sent: Vec::new(),
            out: Vec::new(),
            flag: AtomicI32::new(0),
        }
    }
    /// The output so far, emptied.
    pub fn take(&mut self) -> String {
        String::from_utf8(std::mem::take(&mut self.out)).unwrap()
    }
}

impl Mission for MissionWorld {
    fn caller(&mut self) -> panes::Result<String> {
        self.caller.clone().map_err(panes::Error::Die)
    }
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
    fn agent_id(&self) -> String {
        self.agent_id.clone()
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
    fn out(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.out.extend_from_slice(bytes);
        Ok(())
    }
    fn pending(&self) -> &AtomicI32 {
        &self.flag
    }
}
