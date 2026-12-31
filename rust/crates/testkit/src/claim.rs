//! An in-memory pane for `tmux-agents-start`'s takeover: its options and
//! tty, stdin, records, other owners and what the launcher changed.
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use ta_tmux::ports::{Claimer, Code};

pub struct ClaimWorld {
    pub pane: String,
    /// The pane's `#{...}` and `@option` values.
    pub options: BTreeMap<String, String>,
    pub stdin: Option<String>,
    pub vars: BTreeMap<String, String>,
    /// `pane_agent_command --detect`; 1 means no live agent.
    pub detect: i32,
    /// Panes holding each `@agent_id`.
    pub owners: BTreeMap<String, String>,
    pub records: BTreeSet<String>,
    /// `if-shell` guards that hold; others leave the pane unchanged.
    pub guard_holds: bool,
    pub claimable: bool,
    pub calls: Vec<String>,
}

impl Default for ClaimWorld {
    fn default() -> Self {
        let mut options = BTreeMap::new();
        options.insert("#{pane_tty}".into(), "/dev/ttys001".into());
        Self {
            pane: "%1".into(),
            options,
            stdin: Some("/dev/ttys001".into()),
            vars: BTreeMap::new(),
            detect: 1,
            owners: BTreeMap::new(),
            records: BTreeSet::new(),
            guard_holds: true,
            claimable: true,
            calls: Vec::new(),
        }
    }
}

impl ClaimWorld {
    pub fn set(&mut self, key: &str, value: &str) {
        self.options.insert(key.into(), value.into());
    }
    fn get(&self, key: &str) -> OsString {
        self.options
            .get(key)
            .map(OsString::from)
            .unwrap_or_default()
    }
    /// Apply `set-option -p[u] -t PANE KEY [VALUE]` actions joined by ` ; `.
    fn apply(&mut self, action: &str) {
        for step in action.split(" ; ") {
            let words: Vec<_> = step.split(' ').collect();
            match words[..] {
                ["set-option", "-p", "-t", _, key, value] => self.set(key, value),
                ["set-option", "-pu", "-t", _, key] => drop(self.options.remove(key)),
                _ => panic!("unexpected action {step}"),
            }
        }
    }
}

impl Claimer for ClaimWorld {
    fn self_pane(&mut self) -> Code<String> {
        Ok(self.pane.clone())
    }
    fn display(&self, _: &str, format: &str, _: bool) -> Code<OsString> {
        let key = format.trim_start_matches("#{").trim_end_matches('}');
        Ok(match key.starts_with('@') {
            true => self.get(key),
            false => self.get(format),
        })
    }
    fn option(&self, _: &str, key: &str) -> OsString {
        self.get(key)
    }
    fn agent_id(&self, _: &str) -> OsString {
        self.get("@agent_id")
    }
    fn stdin_tty(&self) -> Option<OsString> {
        self.stdin.as_deref().map(OsString::from)
    }
    fn var(&self, key: &str) -> Option<OsString> {
        self.vars.get(key).map(OsString::from)
    }
    fn detect(&self, _: &str) -> i32 {
        self.detect
    }
    fn owners(&self, id: &OsStr) -> Code<OsString> {
        let id = id.to_string_lossy();
        Ok(self
            .owners
            .get(id.as_ref())
            .map(OsString::from)
            .unwrap_or_default())
    }
    fn has_record(&self, id: &OsStr) -> bool {
        self.records.contains(id.to_string_lossy().as_ref())
    }
    fn if_shell(&mut self, _: &str, guard: &str, action: &OsStr) -> Code<()> {
        let action = action.to_string_lossy().into_owned();
        self.calls.push(format!("if-shell {guard}"));
        if self.guard_holds {
            self.apply(&action);
        }
        Ok(())
    }
    fn migrate(&mut self) -> Code<()> {
        self.calls.push("migrate".into());
        Ok(())
    }
    fn claim_id(&mut self, _: &str, id: &OsStr) -> bool {
        self.calls.push(format!("claim {}", id.to_string_lossy()));
        self.claimable
    }
}
