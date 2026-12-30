//! Mission sections: header, notes, history and agent tree.

use super::awk::{awk_eq, cat};
use super::Render;
use crate::list::timefmt::{elapsed, number};

impl<'a> Render<'a, '_> {
    /// Shown missions in record order, then one line for the folded ones.
    pub(super) fn missions(&mut self, expanded: &[bool], project: &[u8]) {
        let mut folded = 0;
        let mut ids = Vec::new();
        for (m, &expanded) in expanded.iter().enumerate() {
            let shown = self.b.missions[m].status != b"done" || expanded || self.opts.all;
            if !shown {
                folded += 1;
                if !ids.is_empty() {
                    ids.extend_from_slice(b", ");
                }
                ids.extend_from_slice(self.b.missions[m].id);
                continue;
            }
            self.mission_header(m, project);
            self.mission_notes(m);
            self.mission_logs(m);
            self.mission_tree(m);
        }
        if folded != 0 {
            self.printer.line(b"", "");
            let text = cat(&[format!("… {folded} earlier done: ").as_bytes(), &ids]);
            self.printer.line(&text, "38;5;240");
        }
    }

    pub(super) fn mission_header(&mut self, m: usize, project: &[u8]) {
        let mission = &self.b.missions[m];
        let status = mission.status;
        let pr = &mut self.printer;
        pr.line(b"", "");
        let style = match status {
            b"active" => "38;5;117",
            b"needs-decision" => "1;30;48;5;214",
            b"ready-to-push" => "38;5;114",
            b"done" => "38;5;240",
            _ => "38;5;245",
        };
        if self.opts.picker {
            let selected = self.opts.selected == cat(&[project, b"/", mission.id]);
            pr.segment(if selected { b"> " } else { b"  " }, "1;38;5;117");
            if mission.history_count != 0.0 {
                let open = mission.history_open != 0.0;
                let arrow = if open { "▾ " } else { "▸ " };
                pr.segment(arrow.as_bytes(), "38;5;245");
            }
        }
        pr.segment(mission.id, "1");
        pr.segment(&cat(&[b"  ", mission.title, b"  "]), "");
        pr.segment(status, style);
        pr.segment(" · ".as_bytes(), "");
        let age = elapsed(self.opts.now - number(mission.update));
        pr.segment(format!("{age} ago").as_bytes(), "38;5;240");
        pr.flush();
    }

    /// Goal, outcome or owner state, and the empty-history note.
    pub(super) fn mission_notes(&mut self, m: usize) {
        let mission = &self.b.missions[m];
        let pr = &mut self.printer;
        if !mission.goal.is_empty() {
            pr.line(&cat(&[b"  ", mission.goal]), "38;5;245");
        }
        let latest = mission.latest;
        if mission.status == b"done" {
            if !mission.done.is_empty() {
                pr.line(&cat(&["  ✓ ".as_bytes(), mission.done]), "38;5;240");
            }
        } else if mission.live == 0.0 && mission.filtered != 0.0 {
            if !latest.is_empty() {
                pr.line(&cat(&[b"  last: ", latest]), "38;5;245");
            }
        } else if mission.live == 0.0 {
            let owner = self.short.get(mission.owner).cloned().unwrap_or_default();
            let last = if latest.is_empty() {
                Vec::new()
            } else {
                cat(&[" · last: ".as_bytes(), latest])
            };
            let text = cat(&["  ⚠ owner gone (".as_bytes(), &owner, b")", &last]);
            pr.line(&text, "1;30;48;5;214");
        }
        if mission.history_open != 0.0 && mission.history_count == 0.0 {
            pr.line(b"  no history yet", "38;5;245");
        }
    }

    /// History lines, wrapped when the history is open.
    pub(super) fn mission_logs(&mut self, m: usize) {
        let mission = &self.b.missions[m];
        let open = mission.history_open != 0.0;
        let logs = self.b.logs.get(mission.id).map(Vec::as_slice);
        for log in logs.unwrap_or_default() {
            let mut prefix = b"  ".to_vec();
            if let Some(time) = log.time {
                let age = elapsed(self.opts.now - number(time));
                prefix.extend_from_slice(format!("{age} ago · ").as_bytes());
                prefix.extend_from_slice(log.kind);
                prefix.extend_from_slice(" · ".as_bytes());
            }
            if open {
                self.printer.wrap(&prefix, &log.text, "38;5;245");
            } else {
                self.printer.line(&cat(&[&prefix, &log.text]), "38;5;245");
            }
        }
    }

    pub(super) fn mission_tree(&mut self, m: usize) {
        let id = self.b.missions[m].id;
        let mut hidden = 0;
        for j in 0..self.order.len() {
            let p = self.order[j];
            let pane = &self.b.panes[p];
            if pane.live() && awk_eq(self.b.root.get(pane.id).copied(), Some(id)) {
                hidden += self.tree(p, 0, b"", false);
            }
        }
        self.done_summary(hidden, 0);
    }
}
