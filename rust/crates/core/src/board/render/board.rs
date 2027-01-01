//! The typed records one board renders: panes, agents, missions and
//! history lines. Text fields hold the bytes the terminal gets.

use std::collections::{HashMap, HashSet};

pub type Text = Vec<u8>;

/// One tmux pane as the board sees it.
#[derive(Clone, Debug, Default)]
pub struct Pane {
    pub id: Text,
    pub name: Text,
    pub dead: bool,
    pub perm: Text,
    pub state: Text,
    pub parent: Text,
    pub activity: Text,
    pub waiting: Text,
    pub tracked: bool,
    pub shell: bool,
    pub command_id: Text,
    pub command_status: Text,
}

impl Pane {
    pub(super) fn live(&self) -> bool {
        self.name != b"-" && !self.name.is_empty() && !self.dead && !self.shell
    }

    /// The shared list rank and status text.
    pub(super) fn status(&self) -> (u8, &[u8]) {
        if !self.command_id.is_empty() && self.command_id != b"-" {
            (3, &self.command_status)
        } else if self.dead {
            (5, "✗ exited".as_bytes())
        } else if self.perm != b"-" {
            (0, "⚠ permission".as_bytes())
        } else if self.waiting != b"-" {
            (1, "✉ message waiting".as_bytes())
        } else if self.shell {
            (3, b"shell")
        } else if !self.tracked {
            (3, b"-")
        } else {
            match self.state.as_slice() {
                b"needs_you" => (1, "◆ needs you".as_bytes()),
                b"idle" => (3, "○ idle".as_bytes()),
                b"done" => (4, "✓ done".as_bytes()),
                _ => (2, "⠿ working".as_bytes()),
            }
        }
    }
}

/// The agent a pane runs.
#[derive(Clone, Debug, Default)]
pub struct Agent {
    pub kind: Text,
    pub model: Text,
    pub project: Text,
    pub role: Text,
}

#[derive(Clone, Debug, Default)]
pub struct Mission {
    pub id: Text,
    pub title: Text,
    pub owner: Text,
    pub status: Text,
    pub updated: f64,
    pub latest: Text,
    pub done: Text,
    pub done_time: f64,
    pub history_count: usize,
    pub history_open: bool,
    pub live: bool,
    pub goal: Text,
    /// The owner is hidden from this board.
    pub filtered: bool,
}

/// A history line: time and kind only when the line is timed.
#[derive(Clone, Debug, Default)]
pub struct LogLine {
    pub time: Option<f64>,
    pub kind: Text,
    pub text: Text,
}

#[derive(Clone, Debug, Default)]
pub struct Board {
    pub project: Text,
    pub width: f64,
    /// No mission records at all.
    pub missing: bool,
    /// In list order; only the first pane with an id counts.
    pub panes: Vec<Pane>,
    pub agents: HashMap<Text, Agent>,
    /// (pane, project) pairs the pane's parent chain reaches.
    pub placement: HashSet<(Text, Text)>,
    pub missions: Vec<Mission>,
    /// Helper count and limit by pane.
    pub helpers: HashMap<Text, (Text, Text)>,
    /// Panes shown even when done.
    pub keep: HashSet<Text>,
    /// Mission roots: pane to mission id.
    pub root: HashMap<Text, Text>,
    pub logs: HashMap<Text, Vec<LogLine>>,
}

/// A decimal field as a number; anything else is 0.
pub fn num(t: &[u8]) -> f64 {
    std::str::from_utf8(t)
        .ok()
        .and_then(|t| t.trim().parse().ok())
        .filter(|n: &f64| n.is_finite())
        .unwrap_or(0.0)
}

/// The SGR parameters `color()` gives a status.
pub(super) fn status_style(status: &[u8]) -> &'static str {
    match std::str::from_utf8(status).unwrap_or_default() {
        "⚠ permission" => "1;97;41",
        "◆ needs you" | "✉ message waiting" => "1;30;48;5;214",
        "⠿ working" => "38;5;117",
        "○ idle" | "↺ closed" => "38;5;244",
        "✓ done" => "38;5;114",
        _ => "38;5;240",
    }
}
