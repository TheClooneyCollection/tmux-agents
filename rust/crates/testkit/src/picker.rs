//! A fake [`Picker`]: tmux answers by argument line, every effect logged.
use std::collections::HashMap;
use ta_tmux::{
    panes::{Error, Result},
    ports::Picker,
};

pub struct PickerWorld {
    /// `tmux` answers keyed by the space-joined arguments; unknown lines
    /// answer empty.
    pub answers: HashMap<String, String>,
    /// Lines whose `tmux` call fails.
    pub failing: Vec<String>,
    pub in_tmux: bool,
    pub prefix: String,
    /// What `resume` returns.
    pub resumed: std::result::Result<String, String>,
    /// Every effect in order: `tmux ...`, `rm ID`, `run NAME ...`,
    /// `resume ID`, `show TARGET`, `attach SESSION WINDOW`, `reopen ...`.
    pub log: Vec<String>,
}

impl Default for PickerWorld {
    fn default() -> Self {
        Self {
            answers: HashMap::new(),
            failing: Vec::new(),
            in_tmux: true,
            prefix: "agents".into(),
            resumed: Ok(String::new()),
            log: Vec::new(),
        }
    }
}

impl PickerWorld {
    pub fn answer(&mut self, args: &str, out: &str) {
        self.answers.insert(args.into(), out.into());
    }
    /// The logged lines except tmux reads (`display-message -p`, `show-options`).
    pub fn effects(&self) -> Vec<&str> {
        let read = |l: &&str| {
            l.starts_with("tmux display-message -p") || l.starts_with("tmux show-options")
        };
        self.log
            .iter()
            .map(String::as_str)
            .filter(|l| !read(l))
            .collect()
    }
}

impl Picker for PickerWorld {
    fn require(&self) -> Result<()> {
        if self.in_tmux {
            Ok(())
        } else {
            Err(Error::Die("not inside tmux".into()))
        }
    }
    fn tmux(&mut self, args: &[&str]) -> Result<String> {
        let line = args.join(" ");
        self.log.push(format!("tmux {line}"));
        if self.failing.contains(&line) {
            return Err(Error::Fail);
        }
        Ok(self.answers.get(&line).cloned().unwrap_or_default())
    }
    fn prefix(&self) -> String {
        self.prefix.clone()
    }
    fn remove_record(&mut self, id: &str) -> Result<()> {
        self.log.push(format!("rm {id}"));
        Ok(())
    }
    fn run(&mut self, name: &str, args: &[&str]) -> Result<()> {
        self.log.push(format!("run {name} {}", args.join(" ")));
        Ok(())
    }
    fn resume(&mut self, id: &str) -> std::result::Result<String, String> {
        self.log.push(format!("resume {id}"));
        self.resumed.clone()
    }
    fn viewer(&self) -> String {
        "'/bin/tmux-agents'".into()
    }
    fn show_command(&mut self, target: &str) -> Result<()> {
        self.log.push(format!("show {target}"));
        Ok(())
    }
    fn attach(&mut self, session: &str, window: &str) -> Result<()> {
        self.log.push(format!("attach {session} {window}"));
        Ok(())
    }
    fn reopen(&mut self, args: &[&str]) -> Result<()> {
        self.log.push(format!("reopen {}", args.join(" ")));
        Ok(())
    }
}
