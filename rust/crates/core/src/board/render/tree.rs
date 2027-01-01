//! Agent trees under missions, the pinned section and unassigned panes.

use super::board::{num, status_style, Pane};
use super::bytes::{cat, spaces};
use super::printer::SPIN;
use super::Render;

impl<'a> Render<'a, '_> {
    pub(super) fn done_summary(&mut self, count: i64, depth: i64) {
        if count != 0 {
            let text = cat(&[&spaces(depth * 2 + 2), format!("✓ {count} done").as_bytes()]);
            self.printer.line(&text, "2");
        }
    }

    /// `board_tree`: prints kept nodes and returns how many were folded.
    pub(super) fn tree(
        &mut self,
        p: usize,
        depth: i64,
        visited: &[&[u8]],
        unassigned: bool,
    ) -> i64 {
        let id = self.panes[p].id.as_slice();
        if visited.contains(&id) || self.assigned[p] {
            return 0;
        }
        let visited = [visited, &[id]].concat();
        self.assigned[p] = true;
        let show = self.keep.contains(id) || self.opts.show_done;
        if show {
            self.node(p, depth);
        }
        let mut hidden = 0;
        for j in 0..self.order.len() {
            let child = self.order[j];
            let c = self.panes[child];
            if !c.live() || c.parent != id || (unassigned && !self.in_project(&c.id)) {
                continue;
            }
            // Each mission root is rendered separately, never inside its parent tree.
            if self.rooted(&c.id) {
                continue;
            }
            hidden += self.tree(child, depth + 1, &visited, unassigned);
        }
        if !show {
            return hidden + 1;
        }
        self.done_summary(hidden, depth + 1);
        0
    }

    /// Glyph, status word and style for a tree node.
    pub(super) fn node_status(&self, pane: &'a Pane) -> (&'a [u8], &'a [u8], &'static str) {
        let (_, mut status) = pane.status();
        let running = matches!(self.opts.view.as_slice(), b"running" | b"current-running");
        if running
            && pane.perm == b"-"
            && pane.waiting == b"-"
            && !matches!(
                pane.state.as_slice(),
                b"working" | b"needs_you" | b"idle" | b"done"
            )
        {
            status = b"-";
        }
        let style = status_style(status);
        let space = status.iter().position(|&c| c == b' ');
        let glyph: &[u8] = match space {
            _ if status == b"-" => "·".as_bytes(),
            Some(space) => &status[..space],
            None => b"",
        };
        if let Some(space) = space.filter(|&s| s > 0) {
            status = &status[space + 1..];
        }
        (glyph, status, style)
    }

    pub(super) fn node(&mut self, p: usize, depth: i64) {
        let pane = self.panes[p];
        let short = self.short.get(&pane.name).cloned().unwrap_or_default();
        let (glyph, status, style) = self.node_status(pane);
        let activity = pane.activity.as_slice();
        let helpers = self.b.helpers.get(&pane.id);
        let agent = self.b.agents.get(&pane.id);
        let kind = agent.map(|a| a.kind.as_slice()).unwrap_or_default();
        let model = agent.map(|a| a.model.as_slice()).unwrap_or_default();

        let pr = &mut self.printer;
        pr.segment(&spaces(depth * 2 + 2), "");
        pr.segment(glyph, if status == b"working" { SPIN } else { style });
        pr.segment(&cat(&[b" ", &short]), "");
        if let Some((count, limit)) = helpers {
            let full = num(count) >= num(limit);
            let end: &[u8] = if full { b" agents) full" } else { b" agents)" };
            let text = cat(&[b" (", count, b"/", limit, end]);
            pr.segment(&text, if full { "1" } else { "" });
        }
        pr.segment(b"  ", "");
        pr.segment(&cat(&[kind, " · ".as_bytes(), model]), "38;5;245");
        if status != b"working" {
            pr.segment(b"  ", "");
            pr.segment(status, style);
        }
        if activity != b"-" && !activity.is_empty() {
            pr.segment(&cat(&[b"  ", activity]), "38;5;245");
        }
        pr.flush();
    }

    /// Live, in this project and not yet drawn under a mission.
    pub(super) fn loose(&self, p: usize) -> bool {
        let pane = self.panes[p];
        pane.live() && self.in_project(&pane.id) && !self.assigned[p]
    }

    pub(super) fn pinned(&mut self) {
        let mut pinned = false;
        for j in 0..self.order.len() {
            let p = self.order[j];
            let id = self.panes[p].id.as_slice();
            let main = self.panes[p].live() && self.in_project(id) && self.is_main(id);
            if main && !self.rooted(id) {
                if !pinned {
                    pinned = true;
                    self.printer.line(b"", "");
                    self.printer.line("▸ pinned".as_bytes(), "1;38;5;180");
                }
                self.tree(p, 0, &[], true);
            }
        }
    }

    pub(super) fn unassigned(&mut self) {
        if self.order.iter().any(|&p| self.loose(p)) {
            self.printer.line(b"", "");
            self.printer.line("▸ unassigned".as_bytes(), "1;38;5;180");
        }
        // Roots first, then any remaining cyclic/orphan graph components.
        let mut hidden = 0;
        for j in 0..self.order.len() {
            let p = self.order[j];
            if self.loose(p) && !self.in_project(&self.panes[p].parent) {
                hidden += self.tree(p, 0, &[], true);
            }
        }
        for j in 0..self.order.len() {
            let p = self.order[j];
            if self.loose(p) {
                hidden += self.tree(p, 0, &[], true);
            }
        }
        self.done_summary(hidden, 0);
    }
}
