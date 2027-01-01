//! `tmux-notes`' part of the fake world over a real state root (a
//! temporary directory the test owns), so the notes store runs unchanged.
use crate::World;
use std::path::PathBuf;
use ta_store::paths::Paths;
use ta_tmux::ports::{Code, Notes};

pub struct NotesState {
    /// `XDG_STATE_HOME`.
    pub state: PathBuf,
    /// What `claim` returns.
    pub id: Code<String>,
    /// The statusline pane's raw `@agent_id` output.
    pub pane_id: Option<Vec<u8>>,
    pub now: f64,
    pub froms: Vec<String>,
}
pub type NotesWorld = World<NotesState>;

impl Default for NotesState {
    fn default() -> Self {
        Self {
            state: PathBuf::new(),
            id: Err(1),
            pane_id: None,
            now: 0.0,
            froms: Vec::new(),
        }
    }
}

impl NotesWorld {
    /// The agent `%1` as the caller, with records under STATE.
    pub fn notes(state: PathBuf, id: &str) -> Self {
        let x = NotesState {
            state,
            id: Ok(id.into()),
            ..NotesState::default()
        };
        let mut w = World {
            caller: "%1".into(),
            x,
            ..World::default()
        };
        w.agent("%1", "me", id);
        w
    }
}

impl Notes for NotesWorld {
    fn pane_id(&self) -> Option<Vec<u8>> {
        self.pane_id.clone()
    }
    fn act_as(&mut self, from: &str) {
        self.froms.push(from.into());
    }
    fn claim(&mut self, pane: &str) -> Code<String> {
        self.log(format!("claim {pane}"));
        self.id.clone()
    }
    fn paths(&self) -> Paths {
        Paths::new(
            "/nonexistent".into(),
            Some(self.state.clone().into()),
            "/tmp/test-sock,1,0".into(),
        )
    }
    fn now(&self) -> f64 {
        self.now
    }
}
