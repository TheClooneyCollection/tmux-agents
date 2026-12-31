//! An in-memory `tmux-agents open` world: panes with display values,
//! clients and the tmux commands it ran.
use std::collections::BTreeMap;
use ta_tmux::{
    panes::{Error, Result},
    ports::Opener,
};

#[derive(Default)]
pub struct OpenWorld {
    /// The caller's pane; `None` fails identification.
    pub caller: Option<String>,
    /// `@agent` names to pane ids.
    pub names: BTreeMap<String, String>,
    /// `display-message` answers by pane and format.
    pub display: BTreeMap<(String, String), String>,
    pub shells: Vec<String>,
    pub clients: String,
    pub prefix: String,
    pub viewer: Vec<String>,
    pub untrusted: bool,
    /// tmux commands that fail, by first word.
    pub failing: Vec<String>,
    pub ran: Vec<Vec<String>>,
    pub out: Vec<String>,
}

impl OpenWorld {
    pub fn pane(&mut self, pane: &str, name: &str, session: &str, session_name: &str) {
        self.names.insert(name.into(), pane.into());
        let mut set = |format: &str, value: &str| {
            self.display
                .insert((pane.into(), format.into()), value.into());
        };
        set("#{pane_dead}", "0");
        set("#{session_id}", session);
        set("#{session_name}", session_name);
    }
}

impl Opener for OpenWorld {
    fn require_trusted(&self) -> Result<()> {
        match self.untrusted {
            true => Err(Error::Die("needs a trusted pane".into())),
            false => Ok(()),
        }
    }
    fn require(&self) -> Result<()> {
        Ok(())
    }
    fn ensure_ids(&mut self) -> Result<()> {
        Ok(())
    }
    fn identify(&mut self) -> Result<String> {
        self.caller.clone().ok_or(Error::Fail)
    }
    fn find(&self, name: &str) -> String {
        self.names.get(name).cloned().unwrap_or_default()
    }
    fn require_agent(&self, pane: &str) -> Result<()> {
        match self.shells.iter().any(|s| s == pane) {
            true => Err(Error::Die(format!("{pane} is a shell pane"))),
            false => Ok(()),
        }
    }
    fn display(&self, pane: &str, format: &str) -> Result<String> {
        let key = (pane.to_owned(), format.to_owned());
        self.display.get(&key).cloned().ok_or(Error::Fail)
    }
    fn clients(&self) -> Result<String> {
        Ok(self.clients.clone())
    }
    fn prefix(&self) -> String {
        self.prefix.clone()
    }
    fn viewer(&self) -> Vec<String> {
        self.viewer.clone()
    }
    fn tmux(&mut self, args: &[&str]) -> Result<()> {
        self.ran.push(args.iter().map(|a| a.to_string()).collect());
        match self.failing.iter().any(|f| f == args[0]) {
            true => Err(Error::Fail),
            false => Ok(()),
        }
    }
    fn out(&mut self, text: &str) {
        self.out.push(text.into());
    }
}
