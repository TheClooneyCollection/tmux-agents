//! The production [`Closed`]: tmux panes and the session records.
use super::super::super::create::caller::record;
use std::io::Write;
use ta_core::ids::valid_agent_id;
use ta_store::identity::record_ids_by_name;
use ta_store::paths::Paths;
use ta_tmux::cmd::Tmux;
use ta_tmux::ports::{Closed, Code};

/// `find_pane_by_id ID`: the first live pane holding `id`, else empty.
pub fn pane_by_id(tmux: &Tmux, id: &str) -> String {
    if !valid_agent_id(id) {
        return String::new();
    }
    let out = tmux.run(&["list-panes", "-a", "-F", "#{pane_id} #{@agent_id}"]);
    let out = out.map(|o| o.stdout).unwrap_or_default();
    let text = String::from_utf8_lossy(&out);
    for line in text.lines() {
        let mut words = line.split_ascii_whitespace();
        if let (Some(pane), Some(aid)) = (words.next(), words.next()) {
            if aid == id {
                return pane.to_owned();
            }
        }
    }
    String::new()
}

pub struct Live<'a>(pub &'a Tmux);

impl Closed for Live<'_> {
    fn pane_by_id(&self, id: &str) -> String {
        pane_by_id(self.0, id)
    }
    fn label(&self, pane: &str) -> String {
        let out = self
            .0
            .run(&["display-message", "-p", "-t", pane, "#{@agent}"]);
        let out = out.map(|o| o.stdout).unwrap_or_default();
        String::from_utf8_lossy(&out)
            .trim_end_matches('\n')
            .to_owned()
    }
    fn record(&self, id: &str, key: &str) -> Code<String> {
        record(id, key)
    }
    fn has_record(&self, id: &str) -> bool {
        Paths::from_env().sessions_dir().join(id).is_file()
    }
    fn ids_by_name(&self, name: &str) -> Vec<String> {
        record_ids_by_name(&Paths::from_env().sessions_dir(), name.as_bytes())
    }
    fn ids(&self) -> Vec<String> {
        let dir = Paths::from_env().sessions_dir();
        let entries = std::fs::read_dir(&dir).into_iter().flatten().flatten();
        let mut ids: Vec<_> = entries
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        ids.sort();
        ids
    }
    fn out(&mut self, text: &str) {
        print!("{text}");
    }
    fn err(&mut self, text: &str) {
        let _ = std::io::stderr().write_all(text.as_bytes());
    }
}
