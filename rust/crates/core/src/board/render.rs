//! The terminal mission board (`LIST_BOARD=1`) and the board hint
//! (`BOARD_HINT`), ported from the `board_*` half of
//! `bin/tmux-agents-list.awk`.
//!
//! The awk runs under `LC_ALL=C`: lengths and `substr` count bytes, and
//! fields that look numeric compare as numbers. Values the awk never set are
//! `None` here, because an unset awk value equals both `""` and `0`.

mod awk;
mod mission;
mod parse;
mod printer;
mod tree;

use crate::list::timefmt::{field_is_one, number};
#[cfg(test)]
use awk::awk_ge;
use awk::{awk_eq, bar, cat, contains};
use parse::{pair, parse, Board, Pane};
use printer::Printer;
use std::collections::HashMap;

/// The environment the awk reads in board mode.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub now: f64,
    pub color: bool,
    pub spin: bool,
    pub show_done: bool,
    pub all: bool,
    pub picker: bool,
    pub selected: Vec<u8>,
    pub view: Vec<u8>,
}

/// The `BOARD_HINT` output: the hint wrapped to `columns` in style 2.
pub fn hint(text: &[u8], columns: &[u8], opts: &Options) -> Vec<u8> {
    let mut printer = Printer::new(number(columns), opts);
    printer.wrap(b"", text, "2");
    printer.out
}

struct Render<'a, 'o> {
    b: Board<'a>,
    opts: &'o Options,
    printer: Printer<'o>,
    order: Vec<usize>,
    assigned: Vec<bool>,
    short: HashMap<Vec<u8>, Vec<u8>>,
    short_count: HashMap<Vec<u8>, usize>,
}

impl<'a> Render<'a, '_> {
    fn pane(&self, id: &[u8]) -> Option<&Pane<'a>> {
        self.b.index.get(id).map(|&i| &self.b.panes[i])
    }

    fn live(&self, id: &[u8]) -> bool {
        self.pane(id).is_some_and(Pane::live)
    }

    fn parent(&self, id: &[u8]) -> &'a [u8] {
        self.pane(id).map(|p| p.parent).unwrap_or_default()
    }

    fn rooted(&self, id: &[u8]) -> bool {
        self.b.root.get(id).is_some_and(|r| !r.is_empty())
    }

    fn is_main(&self, id: &[u8]) -> bool {
        self.b.role.get(id).copied() == Some(b"main")
    }

    /// Ownership keeps project descendants visible when their cwd changes.
    fn in_project(&self, id: &[u8]) -> bool {
        let project = self.b.project.unwrap_or_default();
        let mut id = id;
        let mut seen = Vec::new();
        while self.live(id) && !contains(&seen, &bar(id)) {
            if awk_eq(self.b.project_of.get(id).copied(), self.b.project)
                || self.b.placement.contains(&pair(id, project))
            {
                return true;
            }
            seen.extend(bar(id));
            id = self.parent(id);
        }
        false
    }

    /// Names are shortened against the mission project.
    fn register(&mut self, name: &[u8]) {
        if self.short.contains_key(name) {
            return;
        }
        let project = self.b.project.unwrap_or_default();
        let project: &[u8] = if project == b"home" { b"~" } else { project };
        let mut short = name;
        if let Some(dash) = name.iter().position(|&c| c == b'-').filter(|&d| d > 0) {
            short = &name[dash + 1..];
        }
        let short = match short.strip_prefix(cat(&[project, b"-"]).as_slice()) {
            Some(rest) => rest.to_vec(),
            None => name.to_vec(),
        };
        *self.short_count.entry(short.clone()).or_default() += 1;
        self.short.insert(name.to_vec(), short);
    }

    /// Rank order and short names for every live pane.
    fn order_and_names(&mut self) {
        let n = self.b.panes.len();
        // Stable sort by the shared list rank without changing pane order.
        self.order = (0..n).collect();
        let panes = &self.b.panes;
        self.order.sort_by_key(|&p| panes[p].status().0);
        for p in 0..n {
            let (live, name) = (self.b.panes[p].live(), self.b.panes[p].name);
            if live {
                self.register(name);
            }
        }
    }

    /// Preserve non-done nodes and their ancestors, including cycles safely.
    fn keep_ancestors(&mut self) {
        for p in 0..self.b.panes.len() {
            let pane = &self.b.panes[p];
            let done = pane.status().1 == "✓ done".as_bytes();
            if !pane.live() || (done && !self.is_main(pane.id)) {
                continue;
            }
            let mut id = pane.id;
            let mut seen = Vec::new();
            while self.live(id) && !contains(&seen, &bar(id)) {
                self.b.keep.insert(id.to_vec());
                seen.extend(bar(id));
                if self.rooted(id) {
                    break;
                }
                id = self.parent(id);
            }
        }
    }

    /// Registers owners, then marks the three latest done missions open.
    fn expanded(&mut self) -> Vec<bool> {
        let mut done: Vec<(usize, f64)> = Vec::new();
        for m in 0..self.b.missions.len() {
            let owner = self.b.missions[m].owner;
            self.register(owner);
            let mission = &self.b.missions[m];
            if mission.status == b"done" {
                let t = if mission.done_time != 0.0 {
                    mission.done_time
                } else {
                    number(mission.update)
                };
                let mut k = done.len();
                while k > 0 && done[k - 1].1 < t {
                    k -= 1;
                }
                done.insert(k, (m, t));
            }
        }
        let names: Vec<Vec<u8>> = self.short.keys().cloned().collect();
        for name in names {
            if self.short_count[&self.short[&name]] > 1 {
                self.short.insert(name.clone(), name);
            }
        }
        let mut expanded = vec![false; self.b.missions.len()];
        for &(m, _) in done.iter().take(3) {
            expanded[m] = true;
        }
        expanded
    }

    fn run(&mut self) {
        self.order_and_names();
        self.keep_ancestors();
        let expanded = self.expanded();
        let project = self.b.project.unwrap_or_default();
        let title = cat(&["Mission board · ".as_bytes(), project]);
        self.printer.line(&title, "1");
        self.pinned();
        if self.b.missing.is_some_and(field_is_one) {
            self.printer.line(b"No mission records (M<N>.mission)", "");
        }
        self.missions(&expanded, project);
        self.unassigned();
    }
}

/// The whole `LIST_BOARD=1` output for one board's records.
pub fn render(input: &[u8], opts: &Options) -> Vec<u8> {
    let b = parse(input);
    let printer = Printer::new(b.width, opts);
    let assigned = vec![false; b.panes.len()];
    let mut r = Render {
        b,
        opts,
        printer,
        order: Vec::new(),
        assigned,
        short: HashMap::new(),
        short_count: HashMap::new(),
    };
    r.run();
    r.printer.out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(bytes: Vec<u8>) -> String {
        String::from_utf8(bytes).unwrap()
    }

    /// A P row with the fields the board reads.
    fn pane(id: &str, name: &str, state: &str, parent: &str, activity: &str) -> String {
        let mut f = vec![""; 29];
        f[0] = "P";
        f[1] = id;
        f[2] = name;
        f[3] = "0";
        f[4] = "-";
        f[5] = state;
        f[6] = parent;
        f[8] = activity;
        f[12] = "-";
        f[22] = "1";
        f[23] = "0";
        f[25] = "-";
        f.join("\t")
    }

    fn agent(id: &str, project: &str, role: &str) -> String {
        format!("A\t{id}\tclaude\topus\t{project}\t{role}")
    }

    fn mission(id: &str, status: &str, owner: &str, live: &str, done_time: &str) -> String {
        format!(
            "M\t{id}\tTitle {id}\t{owner}\t{status}\t900\t-\tlatest\tshipped\t{done_time}\t0\t0\t{live}\tgoal\t0"
        )
    }

    fn board(lines: &[String], opts: &Options) -> String {
        text(render((lines.join("\n") + "\n").as_bytes(), opts))
    }

    fn opts() -> Options {
        Options {
            now: 1000.0,
            ..Options::default()
        }
    }

    #[test]
    fn mission_tree_folds_done_children() {
        let lines = [
            "B\tproj\t60\t0".to_string(),
            pane("%1", "claude-proj-main", "idle", "-", "-"),
            pane("%2", "claude-proj-worker", "working", "%1", "busy"),
            pane("%3", "codex-proj-old", "done", "%1", "-"),
            agent("%1", "proj", "main"),
            agent("%2", "proj", "worker"),
            agent("%3", "proj", "worker"),
            mission("M1", "active", "claude-proj-main", "1", "0"),
            "T\t%2\tM1".to_string(),
            "L\tM1\t940\tx\tnote\tsent\tthe\tbrief".to_string(),
            "L\tM1\tplain".to_string(),
        ];
        let want = [
            "Mission board · proj",
            "",
            "▸ pinned",
            "  ○ main  claude · opus  idle",
            "    ✓ 1 done",
            "",
            "M1  Title M1  active · 1m ago",
            "  goal",
            "  1m ago · note · sent  the  brief",
            "  plain",
            "  ⠿ worker  claude · opus  busy",
        ];
        assert_eq!(board(&lines, &opts()), want.join("\n") + "\n");
        let shown = Options {
            show_done: true,
            ..opts()
        };
        assert!(board(&lines, &shown)
            .contains("  ○ main  claude · opus  idle\n    ✓ old  claude · opus  done\n"));
    }

    #[test]
    fn fit_full_helpers_and_spin() {
        let lines = [
            "B\tproj\t24\t0".to_string(),
            pane(
                "%2",
                "claude-proj-worker",
                "working",
                "-",
                "a long activity",
            ),
            agent("%2", "proj", "worker"),
            "H\t%2\t2\t2".to_string(),
        ];
        assert_eq!(
            board(&lines, &opts()),
            "Mission board · proj\n\n▸ unassigned\n  ⠿ worker (2/2 agents)…\n"
        );
        let coloured = Options {
            color: true,
            spin: true,
            ..opts()
        };
        let mut wide = lines[1..3].to_vec();
        wide.insert(0, "B\tproj\t80\t0".to_string());
        let out = board(&wide, &coloured);
        let want = "  \x1b[38;5;117m\x01\x1b[0m worker  \x1b[38;5;245mclaude · opus\x1b[0m";
        assert!(out.contains(want), "{out:?}");
    }

    #[test]
    fn done_missions_fold_after_three() {
        let mut lines = vec!["B\tproj\t80\t1".to_string()];
        for (i, t) in ["5", "7", "6", "1"].iter().enumerate() {
            lines.push(mission(&format!("M{i}"), "done", "x", "0", t));
        }
        let out = board(&lines, &opts());
        assert!(out.contains("No mission records (M<N>.mission)\n"), "{out}");
        assert!(out.ends_with("\n\n… 1 earlier done: M3\n"), "{out}");
        assert!(out.contains("M1  Title M1  done · 1m ago\n  goal\n  ✓ shipped\n"));
        let all = Options {
            all: true,
            ..opts()
        };
        assert!(!board(&lines, &all).contains("earlier done"));
    }

    #[test]
    fn owner_gone_and_picker() {
        let lines = [
            "B\tproj\t80\t0".to_string(),
            mission("M1", "needs-decision", "claude-proj-a", "0", "0"),
        ];
        let picker = Options {
            picker: true,
            selected: b"proj/M1".to_vec(),
            ..opts()
        };
        let out = board(&lines, &picker);
        assert!(out.contains("\n> M1  Title M1  needs-decision"), "{out}");
        assert!(out.contains("  ⚠ owner gone (a) · last: latest\n"), "{out}");
    }

    #[test]
    fn wrap_indents_and_hint() {
        let o = Options::default();
        let mut pr = Printer::new(10.0, &o);
        pr.wrap("  ab · ".as_bytes(), b"one two three", "");
        let want = [
            "  ab · one",
            "        tw",
            "       o t",
            "       hre",
            "       e",
        ];
        assert_eq!(text(pr.out), want.join("\n") + "\n");
        let mut pr = Printer::new(4.0, &o);
        pr.wrap(b"long: ", b"xy", "");
        assert_eq!(text(pr.out), "long\n: \nxy\n");
        let coloured = Options { color: true, ..o };
        assert_eq!(text(hint(b"abc", b"x", &coloured)), "\x1b[2mabc\x1b[0m\n");
    }

    #[test]
    fn awk_comparisons() {
        assert!(awk_eq(None, None));
        assert!(awk_eq(None, Some(b"0.0")));
        assert!(awk_eq(Some(b""), None));
        assert!(!awk_eq(Some(b"x"), None));
        assert!(awk_eq(Some(b"1"), Some(b" 1.0")));
        assert!(!awk_eq(Some(b"%1"), Some(b"%10")));
        assert!(awk_ge(b"10", b"9"));
        assert!(!awk_ge(b"10", b"9x"));
    }
}
