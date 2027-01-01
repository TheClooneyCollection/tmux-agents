//! The picker actions' part of the fake world: what `resume` returns.
//! Every effect is a call line: `tmux ...`, `rm ID`, `run NAME ...`,
//! `resume ID`, `show TARGET`, `attach SESSION WINDOW`, `reopen ...`.
use crate::World;
use ta_tmux::{panes::Result, ports::Picker};

pub struct PickerState {
    pub resumed: std::result::Result<String, String>,
}
impl Default for PickerState {
    fn default() -> Self {
        let resumed = Ok(String::new());
        Self { resumed }
    }
}
pub type PickerWorld = World<PickerState>;

/// Prefix `agents`, viewer `/opt/my bin/tmux-agents`, `resume` finding no pane.
pub fn picker_world() -> PickerWorld {
    PickerWorld {
        prefix: "agents".into(),
        viewer: vec!["/opt/my bin/tmux-agents".into()],
        ..PickerWorld::default()
    }
}

impl PickerWorld {
    /// `tmux ARGS` answers OUT.
    pub fn answer(&mut self, args: &str, out: &str) {
        self.replies.insert(args.into(), out.into());
    }
    /// The call lines except tmux reads (`display-message -p`, `show-options`).
    pub fn effects(&self) -> Vec<String> {
        let read = |l: &String| {
            l.starts_with("tmux display-message -p") || l.starts_with("tmux show-options")
        };
        self.calls().into_iter().filter(|l| !read(l)).collect()
    }
    fn effect(&self, line: String) -> Result<()> {
        self.log(line);
        Ok(())
    }
}

impl Picker for PickerWorld {
    fn remove_record(&mut self, id: &str) -> Result<()> {
        self.effect(format!("rm {id}"))
    }
    fn run(&mut self, name: &str, args: &[&str]) -> Result<()> {
        self.effect(format!("run {name} {}", args.join(" ")))
    }
    fn resume(&mut self, id: &str) -> std::result::Result<String, String> {
        self.log(format!("resume {id}"));
        self.resumed.clone()
    }
    fn show_command(&mut self, target: &str) -> Result<()> {
        self.effect(format!("show {target}"))
    }
    fn attach(&mut self, session: &str, window: &str) -> Result<()> {
        self.effect(format!("attach {session} {window}"))
    }
    fn reopen(&mut self, args: &[&str]) -> Result<()> {
        self.effect(format!("reopen {}", args.join(" ")))
    }
}
