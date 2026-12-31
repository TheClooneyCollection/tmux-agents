//! A fake [`Board`]: pane rows, probes, environment and git in memory;
//! missions and session records stay real files under `state`.
use std::{
    cell::RefCell,
    collections::HashMap,
    io,
    path::{Path, PathBuf},
};
use ta_core::{
    board::model::Git,
    json::{Map, Value},
};
use ta_tmux::ports::Board;

pub struct BoardWorld {
    pub state: PathBuf,
    pub rows: Result<Vec<Vec<String>>, String>,
    /// Panes and windows whose `@hidden` is on.
    pub hidden: Vec<String>,
    /// Locations the probe no longer finds (tmux answers nothing for them).
    pub vanished: Vec<String>,
    pub probe_fails: bool,
    pub env: HashMap<String, String>,
    /// Mission project names by pane path.
    pub projects: HashMap<PathBuf, String>,
    pub cwd: Option<PathBuf>,
    pub now: u64,
    pub git: FakeGit,
}

/// Git with fixed repo roots and no history; every call logged.
#[derive(Default)]
pub struct FakeGit {
    pub roots: HashMap<String, String>,
    pub calls: RefCell<Vec<String>>,
}

impl BoardWorld {
    pub fn new(state: &Path) -> Self {
        Self {
            state: state.into(),
            rows: Ok(Vec::new()),
            hidden: Vec::new(),
            vanished: Vec::new(),
            probe_fails: false,
            env: HashMap::new(),
            projects: HashMap::new(),
            cwd: None,
            now: 200,
            git: FakeGit::default(),
        }
    }
}

impl Board for BoardWorld {
    fn state_root(&self) -> PathBuf {
        self.state.clone()
    }
    fn pane_rows(&mut self, _state: &Path, _format: &str) -> Result<Vec<Vec<String>>, String> {
        self.rows.clone()
    }
    /// Answer `show-options -Xq -t LOC @hidden ; display-message -p -t LOC
    /// FORMAT` batches the way tmux does.
    fn probe(&self, args: &[String]) -> Option<Vec<u8>> {
        if self.probe_fails {
            return None;
        }
        let mut out = String::new();
        for command in args.split(|a| a == ";") {
            let [verb, _, _, loc, last] = command else {
                continue;
            };
            if self.vanished.contains(loc) {
                continue;
            }
            match verb.as_str() {
                "show-options" if self.hidden.contains(loc) => out.push_str(&format!("{last} 1\n")),
                "display-message" => {
                    let shown = last.replace("#{pane_id}", loc).replace("#{window_id}", loc);
                    out.push_str(&format!("{shown}\n"));
                }
                _ => {}
            }
        }
        Some(out.into_bytes())
    }
    fn var(&self, key: &str) -> Option<String> {
        self.env.get(key).cloned()
    }
    fn project_name(&self, path: &Path) -> Option<String> {
        self.projects.get(path).cloned()
    }
    fn cwd(&self) -> io::Result<PathBuf> {
        self.cwd
            .clone()
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }
    fn now(&self) -> u64 {
        self.now
    }
    fn git(&self) -> &dyn Git {
        &self.git
    }
}

impl Git for FakeGit {
    fn repo_root(&self, path: &str) -> String {
        self.calls.borrow_mut().push(format!("root {path}"));
        self.roots.get(path).cloned().unwrap_or_default()
    }
    fn history(&self, repo: &str, branch: &str, _: &[String], _: &Path, _: &str) -> Value {
        self.calls
            .borrow_mut()
            .push(format!("history {repo} {branch}"));
        let mut m = Map::new();
        m.insert("commits".into(), Value::Array(vec![]));
        m.insert("docs".into(), Value::Array(vec![]));
        Value::Object(m)
    }
    fn document(&self, path: &str, _: &str, _: &str, _: bool) -> Option<(String, String)> {
        self.calls.borrow_mut().push(format!("document {path}"));
        None
    }
}
