//! The production [`Report`]: tmux, the identity records, turn state and
//! the process's stdout and stderr.

use super::{hooks, native, Options, Result};
use crate::self_exe::self_exe;
use std::io::{self, Write};
use ta_core::turn::Tool;
use ta_tmux::ports::Report;

pub(super) struct Live;

impl Report for Live {
    fn out(&mut self, text: &str) {
        print!("{text}");
        let _ = io::stdout().flush();
    }
    fn err(&mut self, text: &str) {
        eprint!("{text}");
    }
    fn drain(&mut self) {
        let _ = io::copy(&mut io::stdin(), &mut io::sink());
    }
    fn live(&self) -> bool {
        hooks::live()
    }
    fn ensure_ids(&mut self) -> Result<()> {
        native::ensure_ids()
    }
    fn migrate(&mut self) -> Result<()> {
        native::migrate_turn_state()
    }
    fn target(&mut self, from: &str, pane: &str) -> Result<String> {
        native::target(from, pane)
    }
    fn get(&self, pane: &str, key: &str) -> Result<String> {
        native::get(pane, key)
    }
    fn agent_name(&mut self, pane: &str) -> Result<String> {
        native::agent_name(pane)
    }
    fn mission_log(&mut self, name: &str, id: &str, line: &str) -> bool {
        let mut cmd = self_exe("tmux-agents-mission");
        cmd.args(["log", "--from", name, "--kind", "report", "--", id, line]);
        cmd.status().is_ok_and(|s| s.success())
    }
    fn track(&mut self, pane: &str) -> Result<()> {
        native::track(pane)
    }
    fn save_work(&mut self, pane: &str) -> Result<()> {
        native::save_work(pane)
    }
    fn set_activity(&mut self, pane: &str, text: &str) -> Result<()> {
        native::set_activity(pane, text)
    }
    fn set_perm(&mut self, pane: &str, on: bool) -> Result<()> {
        native::set_perm(pane, on)
    }
    fn set_working(&mut self, pane: &str) -> Result<()> {
        native::set_working(pane)
    }
    fn progress(&mut self, pane: &str) -> Result<()> {
        native::progress(pane)
    }
    fn needs_you(&mut self, pane: &str, text: &str) -> Result<()> {
        native::needs_you(pane, text)
    }
    fn tool(&mut self, pane: &str, tool: Tool) -> Result<()> {
        hooks::tool_hook(pane, tool)
    }
    fn notify(&mut self, json: &str, agent: &str) -> Result<Option<(String, String, bool)>> {
        let o = Options {
            json,
            agent,
            ..Options::default()
        };
        let hit = hooks::route(&o)?;
        Ok(hit.map(|(pane, rebound, user)| (pane, rebound.to_owned(), user)))
    }
    fn turn_start(&mut self, pane: &str) -> Result<()> {
        hooks::start(pane)
    }
    fn turn_end(&mut self, pane: &str, json: &str, rebound: &str, user_input: bool) -> Result<()> {
        let o = Options {
            json,
            ..Options::default()
        };
        hooks::end(pane, &o, rebound, user_input)
    }
}
