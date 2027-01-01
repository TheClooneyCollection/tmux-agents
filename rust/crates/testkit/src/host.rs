//! The one in-memory [`Host`] and [`Console`]: panes with options, peers
//! and paths, identity records, the caller and both output streams. A
//! command's own fake state is `x`, reached through `Deref`.
use std::{
    cell::RefCell,
    collections::BTreeMap,
    io,
    ops::{Deref, DerefMut},
};
use ta_tmux::{
    panes::{Error, Result},
    ports::{Code, Console, Host},
};

#[derive(Default)]
pub struct HostPane {
    /// `@agent`, `@agent_id`, `@parent`, `@mission` and the like.
    pub options: BTreeMap<String, String>,
    pub shell: bool,
    /// Panes this one is connected to.
    pub peers: Vec<String>,
    pub path: String,
}

#[derive(Default)]
pub struct World<X = ()> {
    pub caller: String,
    pub trusted: bool,
    pub panes: BTreeMap<String, HostPane>,
    /// Identity records by agent ID.
    pub records: BTreeMap<String, BTreeMap<String, String>>,
    /// Effects, one line each.
    pub calls: RefCell<Vec<String>>,
    /// `tmux` replies by the space-joined arguments, else by the first;
    /// others print nothing.
    pub replies: BTreeMap<String, String>,
    /// `tmux` commands that fail, matched the same way.
    pub failing: Vec<String>,
    /// No tmux server answers `require`.
    pub no_tmux: bool,
    /// `ensure_ids` fails with status 1.
    pub ids_fail: bool,
    pub prefix: String,
    pub viewer: Vec<String>,
    pub out: String,
    pub err: String,
    /// Fail stdout writes with this kind.
    pub broken: Option<io::ErrorKind>,
    pub x: X,
}

impl<X> Deref for World<X> {
    type Target = X;
    fn deref(&self) -> &X {
        &self.x
    }
}
impl<X> DerefMut for World<X> {
    fn deref_mut(&mut self) -> &mut X {
        &mut self.x
    }
}

impl<X> World<X> {
    /// An agent pane with a name and ID.
    pub fn agent(&mut self, pane: &str, name: &str, id: &str) -> &mut HostPane {
        self.set(pane, "@agent", name);
        self.set(pane, "@agent_id", id);
        self.panes.get_mut(pane).unwrap()
    }
    pub fn set(&mut self, pane: &str, key: &str, value: &str) {
        let item = self.panes.entry(pane.into()).or_default();
        item.options.insert(key.into(), value.into());
    }
    pub fn connect(&mut self, a: &str, b: &str) {
        self.panes.entry(a.into()).or_default().peers.push(b.into());
        self.panes.entry(b.into()).or_default().peers.push(a.into());
    }
    /// Set record ID's KEY.
    pub fn field(&mut self, id: &str, key: &str, value: &str) {
        let rec = self.records.entry(id.into()).or_default();
        rec.insert(key.into(), value.into());
    }
    pub fn log(&self, call: impl Into<String>) {
        self.calls.borrow_mut().push(call.into());
    }
    pub fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }
}

fn die<T>(message: String) -> Result<T> {
    Err(Error::Die(message))
}

impl<X> Host for World<X> {
    fn require(&self) -> Result<()> {
        match self.no_tmux {
            true => die("not inside tmux".into()),
            false => Ok(()),
        }
    }
    fn trusted(&self) -> bool {
        self.trusted
    }
    fn require_trusted(&self) -> Result<()> {
        self.trusted.then_some(()).ok_or(Error::Fail)
    }
    /// An empty caller fails identification.
    fn identify(&mut self) -> Result<String> {
        match self.caller.is_empty() {
            true => Err(Error::Fail),
            false => Ok(self.caller.clone()),
        }
    }
    fn require_agent(&self, pane: &str) -> Result<()> {
        match self.panes.get(pane).is_some_and(|p| p.shell) {
            true => die(format!("{pane} is a shell pane")),
            false => Ok(()),
        }
    }
    fn find(&self, name: &str) -> String {
        let mut named = self.panes.iter();
        let hit = named.find(|(_, p)| p.options.get("@agent").is_some_and(|n| n == name));
        hit.map(|(k, _)| k.clone()).unwrap_or_default()
    }
    fn resolve(&self, target: &str) -> Result<String> {
        if self.panes.contains_key(target) {
            return Ok(target.into());
        }
        match self.find(target) {
            found if found.is_empty() => die(format!("no agent named '{target}'")),
            found => Ok(found),
        }
    }
    fn resolve_peer(&mut self, pane: &str, target: &str) -> Result<String> {
        let found = self.resolve(target)?;
        match found == pane || self.panes[pane].peers.contains(&found) {
            true => Ok(found),
            false => die(format!("'{target}' is not connected")),
        }
    }
    fn name(&self, pane: &str) -> String {
        self.option(pane, "@agent")
    }
    fn agent_id(&self, pane: &str) -> String {
        self.option(pane, "@agent_id")
    }
    fn option(&self, pane: &str, key: &str) -> String {
        let item = self.panes.get(pane);
        let value = item.and_then(|p| p.options.get(key));
        value.cloned().unwrap_or_default()
    }
    fn record(&self, id: &str, key: &str) -> Option<String> {
        let rec = self.records.get(id)?;
        Some(rec.get(key).cloned().unwrap_or_default())
    }
    fn has_record(&self, id: &str) -> bool {
        self.records.contains_key(id)
    }
    fn ensure_ids(&mut self) -> Code<()> {
        self.log("ensure_ids");
        if self.ids_fail {
            return Err(1);
        }
        Ok(())
    }
    fn migrate(&mut self) -> Code<()> {
        self.log("migrate");
        Ok(())
    }
    fn tmux(&mut self, args: &[&str]) -> Result<String> {
        let line = args.join(" ");
        self.log(format!("tmux {line}"));
        let first = args.first().copied().unwrap_or_default();
        if self.failing.iter().any(|f| *f == line || f == first) {
            return Err(Error::Fail);
        }
        let reply = self.replies.get(&line).or(self.replies.get(first));
        Ok(reply.cloned().unwrap_or_default())
    }
    /// A pane option named by the whole FORMAT answers first.
    fn display(&self, pane: &str, format: &str) -> Result<String> {
        let item = self.panes.get(pane).ok_or(Error::Fail)?;
        match item.options.get(format) {
            Some(value) => Ok(value.clone()),
            None => Ok(format.replace("#{pane_id}", pane)),
        }
    }
    fn viewer(&self) -> Vec<String> {
        self.viewer.clone()
    }
    fn prefix(&self) -> String {
        self.prefix.clone()
    }
}

impl<X> Console for World<X> {
    fn out(&mut self, bytes: &[u8]) -> io::Result<()> {
        if let Some(kind) = self.broken {
            return Err(kind.into());
        }
        self.out += &String::from_utf8_lossy(bytes);
        Ok(())
    }
    fn err(&mut self, text: &str) {
        self.err += text;
    }
}
