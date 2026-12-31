//! An in-memory `tmux-notes` caller over a real state root (a temporary
//! directory the test owns), so the notes store itself runs unchanged.
use std::{io, path::PathBuf};
use ta_store::paths::Paths;
use ta_tmux::ports::{Code, Notes};

pub struct NotesWorld {
    /// `XDG_STATE_HOME`.
    pub state: PathBuf,
    /// What `identity` returns.
    pub id: Code<String>,
    /// The statusline pane's raw `@agent_id` output.
    pub pane_id: Option<Vec<u8>>,
    pub now: f64,
    /// Fail stdout writes with this kind.
    pub broken: Option<io::ErrorKind>,
    pub out: Vec<u8>,
    pub err: String,
    pub froms: Vec<String>,
}

impl NotesWorld {
    pub fn new(state: PathBuf, id: &str) -> Self {
        Self {
            state,
            id: Ok(id.into()),
            pane_id: None,
            now: 0.0,
            broken: None,
            out: Vec::new(),
            err: String::new(),
            froms: Vec::new(),
        }
    }
    pub fn stdout(&self) -> String {
        String::from_utf8_lossy(&self.out).into_owned()
    }
}

impl Notes for NotesWorld {
    fn out(&mut self, bytes: &[u8]) -> io::Result<()> {
        match self.broken {
            Some(kind) => Err(kind.into()),
            None => {
                self.out.extend_from_slice(bytes);
                Ok(())
            }
        }
    }
    fn err(&mut self, text: &str) {
        self.err += text;
    }
    fn pane_id(&self) -> Option<Vec<u8>> {
        self.pane_id.clone()
    }
    fn identity(&mut self, from: &str) -> Code<String> {
        self.froms.push(from.into());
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
