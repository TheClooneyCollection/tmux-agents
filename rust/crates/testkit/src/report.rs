//! `tmux-agent-report`'s part of the fake world: whether tmux answers,
//! the mission logs and Codex notify routing. Effects are call lines.
use crate::World;
use std::collections::BTreeSet;
use ta_core::turn::Tool;
use ta_tmux::ports::{Code, Host, Report};

#[derive(Default)]
pub struct ReportState {
    pub down: bool,
    /// Missions whose log accepts lines.
    pub missions: BTreeSet<String>,
    /// What Codex notify routing finds.
    pub notified: Option<(String, String, bool)>,
}
pub type ReportWorld = World<ReportState>;

impl ReportWorld {
    fn call(&mut self, line: String) -> Code<()> {
        self.log(line);
        Ok(())
    }
}

impl Report for ReportWorld {
    fn drain(&mut self) {
        self.log("drain");
    }
    fn live(&self) -> bool {
        !self.down
    }
    fn target(&mut self, from: &str, pane: &str) -> Code<String> {
        self.log(format!("target {from}|{pane}"));
        match pane.is_empty() {
            true => Ok(self.caller.clone()),
            false if self.panes.contains_key(pane) => Ok(pane.into()),
            false => Ok(String::new()),
        }
    }
    fn get(&self, pane: &str, key: &str) -> Code<String> {
        Ok(self.option(pane, &format!("@{key}")))
    }
    fn agent_name(&mut self, pane: &str) -> Code<String> {
        Ok(self.name(pane))
    }
    fn mission_log(&mut self, name: &str, id: &str, line: &str) -> bool {
        self.log(format!("log {name} {id} {line}"));
        self.missions.contains(id)
    }
    fn track(&mut self, pane: &str) -> Code<()> {
        self.call(format!("track {pane}"))
    }
    fn save_work(&mut self, pane: &str) -> Code<()> {
        self.call(format!("save {pane}"))
    }
    fn set_activity(&mut self, pane: &str, text: &str) -> Code<()> {
        self.set(pane, "@activity", text);
        self.call(format!("activity {pane} {text}"))
    }
    fn set_perm(&mut self, pane: &str, on: bool) -> Code<()> {
        self.call(format!("perm {pane} {on}"))
    }
    fn set_working(&mut self, pane: &str) -> Code<()> {
        self.call(format!("working {pane}"))
    }
    fn progress(&mut self, pane: &str) -> Code<()> {
        self.call(format!("progress {pane}"))
    }
    fn needs_you(&mut self, pane: &str, text: &str) -> Code<()> {
        self.call(format!("needs_you {pane} {text}"))
    }
    fn tool(&mut self, pane: &str, tool: Tool) -> Code<()> {
        self.call(format!("tool {pane} {tool:?}"))
    }
    fn notify(&mut self, json: &str, agent: &str) -> Code<Option<(String, String, bool)>> {
        self.log(format!("notify {json} {agent}"));
        Ok(self.notified.clone())
    }
    fn turn_start(&mut self, pane: &str) -> Code<()> {
        self.call(format!("start {pane}"))
    }
    fn turn_end(&mut self, pane: &str, json: &str, rebound: &str, user: bool) -> Code<()> {
        self.call(format!("end {pane} {json} {rebound} {user}"))
    }
}
