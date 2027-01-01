//! `tmux-agents-start`'s takeover part of the fake world: stdin, the
//! launcher's variables, other owners and the `if-shell` guards. The pane
//! is the caller; its `#{...}` and `@option` values are its options.
use crate::World;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use ta_tmux::ports::{Claimer, Code, Host};

pub struct ClaimState {
    pub stdin: Option<String>,
    pub vars: BTreeMap<String, String>,
    /// `pane_agent_command --detect`; 1 means no live agent.
    pub detect: i32,
    /// Panes holding each `@agent_id`.
    pub owners: BTreeMap<String, String>,
    /// `if-shell` guards that hold; others leave the pane unchanged.
    pub guard_holds: bool,
    pub claimable: bool,
}

impl Default for ClaimState {
    fn default() -> Self {
        Self {
            stdin: Some("/dev/ttys001".into()),
            vars: BTreeMap::new(),
            detect: 1,
            owners: BTreeMap::new(),
            guard_holds: true,
            claimable: true,
        }
    }
}
pub type ClaimWorld = World<ClaimState>;

/// Pane `%1` on `/dev/ttys001`, stdin the same terminal.
pub fn claim_world() -> ClaimWorld {
    let mut w = ClaimWorld {
        caller: "%1".into(),
        ..ClaimWorld::default()
    };
    w.set("%1", "#{pane_tty}", "/dev/ttys001");
    w
}

impl ClaimWorld {
    /// Apply `set-option -p[u] -t PANE KEY [VALUE]` actions joined by ` ; `.
    fn apply(&mut self, action: &str) {
        for step in action.split(" ; ") {
            let words: Vec<_> = step.split(' ').collect();
            match words[..] {
                ["set-option", "-p", "-t", pane, key, value] => self.set(pane, key, value),
                ["set-option", "-pu", "-t", pane, key] => {
                    let item = self.panes.get_mut(pane);
                    drop(item.and_then(|p| p.options.remove(key)))
                }
                _ => panic!("unexpected action {step}"),
            }
        }
    }
}

impl Claimer for ClaimWorld {
    fn self_pane(&mut self) -> Code<String> {
        Ok(self.caller.clone())
    }
    fn must_display(&self, pane: &str, format: &str, _: bool) -> Code<OsString> {
        let key = format.trim_start_matches("#{").trim_end_matches('}');
        let key = if key.starts_with('@') { key } else { format };
        Ok(self.option(pane, key).into())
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
        let owners = self.owners.get(id.to_string_lossy().as_ref());
        Ok(owners.map(OsString::from).unwrap_or_default())
    }
    fn if_shell(&mut self, _: &str, guard: &str, action: &OsStr) -> Code<()> {
        self.log(format!("if-shell {guard}"));
        if self.guard_holds {
            self.apply(&action.to_string_lossy());
        }
        Ok(())
    }
    fn claim_id(&mut self, _: &str, id: &OsStr) -> bool {
        self.log(format!("claim {}", id.to_string_lossy()));
        self.claimable
    }
}
