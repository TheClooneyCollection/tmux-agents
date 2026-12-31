//! An in-memory `tmux-agent-report` world: pane options, the caller, the
//! mission log and both output streams. Effects are kept as call lines.
use std::collections::{BTreeMap, BTreeSet};
use ta_core::turn::Tool;
use ta_tmux::ports::{Code, Report};

#[derive(Default)]
pub struct ReportWorld {
    pub caller: String,
    /// Pane options without the `@`.
    pub panes: BTreeMap<String, BTreeMap<String, String>>,
    pub down: bool,
    /// Missions whose log accepts lines.
    pub missions: BTreeSet<String>,
    /// What Codex notify routing finds.
    pub notified: Option<(String, String, bool)>,
    pub out: String,
    pub err: String,
    pub calls: Vec<String>,
}

impl ReportWorld {
    pub fn set(&mut self, pane: &str, key: &str, value: &str) {
        let options = self.panes.entry(pane.into()).or_default();
        options.insert(key.into(), value.into());
    }
    fn call(&mut self, line: String) -> Code<()> {
        self.calls.push(line);
        Ok(())
    }
}

impl Report for ReportWorld {
    fn out(&mut self, text: &str) {
        self.out += text;
    }
    fn err(&mut self, text: &str) {
        self.err += text;
    }
    fn drain(&mut self) {
        self.calls.push("drain".into());
    }
    fn live(&self) -> bool {
        !self.down
    }
    fn ensure_ids(&mut self) -> Code<()> {
        self.call("ensure_ids".into())
    }
    fn migrate(&mut self) -> Code<()> {
        self.call("migrate".into())
    }
    fn target(&mut self, from: &str, pane: &str) -> Code<String> {
        self.calls.push(format!("target {from}|{pane}"));
        match pane.is_empty() {
            true => Ok(self.caller.clone()),
            false if self.panes.contains_key(pane) => Ok(pane.into()),
            false => Ok(String::new()),
        }
    }
    fn get(&self, pane: &str, key: &str) -> Code<String> {
        let options = self.panes.get(pane);
        Ok(options
            .and_then(|o| o.get(key))
            .cloned()
            .unwrap_or_default())
    }
    fn agent_name(&mut self, pane: &str) -> Code<String> {
        self.get(pane, "agent")
    }
    fn mission_log(&mut self, name: &str, id: &str, line: &str) -> bool {
        self.calls.push(format!("log {name} {id} {line}"));
        self.missions.contains(id)
    }
    fn track(&mut self, pane: &str) -> Code<()> {
        self.call(format!("track {pane}"))
    }
    fn save_work(&mut self, pane: &str) -> Code<()> {
        self.call(format!("save {pane}"))
    }
    fn set_activity(&mut self, pane: &str, text: &str) -> Code<()> {
        self.set(pane, "activity", text);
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
        self.calls.push(format!("notify {json} {agent}"));
        Ok(self.notified.clone())
    }
    fn turn_start(&mut self, pane: &str) -> Code<()> {
        self.call(format!("start {pane}"))
    }
    fn turn_end(&mut self, pane: &str, json: &str, rebound: &str, user: bool) -> Code<()> {
        self.call(format!("end {pane} {json} {rebound} {user}"))
    }
}
