//! An in-memory project server for `tmux-agents chain`: canned tmux
//! answers, the `start chain` hand-off and the warnings printed.
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use ta_tmux::ports::{Code, Projects};

pub struct ProjectsWorld {
    /// Answers by the tmux words joined with spaces; missing ones fail.
    pub answers: BTreeMap<String, Code<String>>,
    pub live: bool,
    pub started: Code<String>,
    pub tmux: Vec<String>,
    pub starts: Vec<(Vec<String>, Vec<String>)>,
    pub warnings: Vec<String>,
}

impl Default for ProjectsWorld {
    fn default() -> Self {
        Self {
            answers: BTreeMap::new(),
            live: false,
            started: Ok(String::new()),
            tmux: Vec::new(),
            starts: Vec::new(),
            warnings: Vec::new(),
        }
    }
}

impl ProjectsWorld {
    pub fn answer(&mut self, words: &str, value: &str) {
        self.answers.insert(words.into(), Ok(value.into()));
    }
}

fn lossy(word: &OsStr) -> String {
    word.to_string_lossy().into_owned()
}

impl Projects for ProjectsWorld {
    fn tmux(&mut self, args: &[&OsStr]) -> Code<Vec<u8>> {
        let line = args.iter().map(|a| lossy(a)).collect::<Vec<_>>().join(" ");
        self.tmux.push(line.clone());
        let found = self.answers.get(&line).cloned();
        let found = found.or_else(|| line.starts_with("set-option").then(|| Ok(String::new())));
        found.unwrap_or(Err(1)).map(String::into_bytes)
    }
    fn has_session(&mut self) -> bool {
        self.live
    }
    fn start(&mut self, args: &[OsString], env: &[(&str, Vec<u8>)]) -> Code<Vec<u8>> {
        let args = args.iter().map(|a| lossy(a)).collect();
        let env = env
            .iter()
            .map(|(k, v)| format!("{k}={}", String::from_utf8_lossy(v)));
        self.starts.push((args, env.collect()));
        self.started.clone().map(String::into_bytes)
    }
    fn warn(&mut self, text: &str) {
        self.warnings.push(text.into());
    }
}
