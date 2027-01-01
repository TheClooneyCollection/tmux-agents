//! The production [`Closed`] on the shared host: live panes by ID and the
//! session record files.
use crate::adapters::sessions_dir;
use ta_core::ids::valid_agent_id;
use ta_store::identity::record_ids_by_name;
use ta_tmux::cmd::Tmux;
use ta_tmux::ports::Closed;

pub type Live<'a> = crate::adapters::live::Live<'a>;

/// `find_pane_by_id ID`: the first live pane holding `id`, else empty.
pub fn pane_by_id(tmux: &Tmux, id: &str) -> String {
    if !valid_agent_id(id) {
        return String::new();
    }
    let out = tmux.run(&["list-panes", "-a", "-F", "#{pane_id} #{@agent_id}"]);
    let out = out.map(|o| o.stdout).unwrap_or_default();
    let text = String::from_utf8_lossy(&out);
    let found = text.lines().find_map(|line| {
        let mut words = line.split_ascii_whitespace();
        let pane = words.next()?;
        (words.next() == Some(id)).then(|| pane.to_owned())
    });
    found.unwrap_or_default()
}

impl Closed for Live<'_> {
    fn pane_by_id(&self, id: &str) -> String {
        pane_by_id(self.p.tmux, id)
    }
    fn ids_by_name(&self, name: &str) -> Vec<String> {
        record_ids_by_name(&sessions_dir(), name.as_bytes())
    }
    fn ids(&self) -> Vec<String> {
        let entries = std::fs::read_dir(sessions_dir())
            .into_iter()
            .flatten()
            .flatten();
        let mut ids: Vec<_> = entries
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        ids.sort();
        ids
    }
}
