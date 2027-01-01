//! The terminal mission board (`LIST_BOARD=1`) and the board hint
//! (`BOARD_HINT`). Lengths count bytes; numbers are plain decimals.

mod board;
mod bytes;
mod mission;
mod printer;
mod tree;

pub use board::{num, Agent, Board, LogLine, Mission, Pane, Text};
use bytes::cat;
use printer::Printer;
use std::collections::{HashMap, HashSet};

/// The board renderer's options.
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
    let mut printer = Printer::new(num(columns), opts);
    printer.wrap(b"", text, "2");
    printer.out
}

struct Render<'a, 'o> {
    b: &'a Board,
    /// The board's panes, the first one per id.
    panes: Vec<&'a Pane>,
    index: HashMap<&'a [u8], usize>,
    keep: HashSet<Text>,
    opts: &'o Options,
    printer: Printer<'o>,
    order: Vec<usize>,
    assigned: Vec<bool>,
    short: HashMap<Vec<u8>, Vec<u8>>,
    short_count: HashMap<Vec<u8>, usize>,
}

impl<'a> Render<'a, '_> {
    fn pane(&self, id: &[u8]) -> Option<&'a Pane> {
        self.index.get(id).map(|&i| self.panes[i])
    }

    fn live(&self, id: &[u8]) -> bool {
        self.pane(id).is_some_and(Pane::live)
    }

    fn parent(&self, id: &[u8]) -> &'a [u8] {
        self.pane(id)
            .map(|p| p.parent.as_slice())
            .unwrap_or_default()
    }

    fn rooted(&self, id: &[u8]) -> bool {
        self.b.root.get(id).is_some_and(|r| !r.is_empty())
    }

    fn is_main(&self, id: &[u8]) -> bool {
        self.b.agents.get(id).is_some_and(|a| a.role == b"main")
    }

    /// Ownership keeps project descendants visible when their cwd changes.
    fn in_project(&self, id: &[u8]) -> bool {
        let project = self.b.project.as_slice();
        let mut id = id;
        let mut seen = HashSet::new();
        while self.live(id) && seen.insert(id) {
            let of = self.b.agents.get(id).map(|a| a.project.as_slice());
            if of.unwrap_or_default() == project
                || self.b.placement.contains(&(id.to_vec(), project.to_vec()))
            {
                return true;
            }
            id = self.parent(id);
        }
        false
    }

    /// Names are shortened against the mission project.
    fn register(&mut self, name: &[u8]) {
        if self.short.contains_key(name) {
            return;
        }
        let project = self.b.project.as_slice();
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
        let panes = self.panes.clone();
        // Stable sort by the shared list rank without changing pane order.
        self.order = (0..panes.len()).collect();
        self.order.sort_by_key(|&p| panes[p].status().0);
        for pane in panes.iter().filter(|p| p.live()) {
            self.register(&pane.name);
        }
    }

    /// Preserve non-done nodes and their ancestors, including cycles safely.
    fn keep_ancestors(&mut self) {
        for p in 0..self.panes.len() {
            let pane = self.panes[p];
            let done = pane.status().1 == "✓ done".as_bytes();
            if !pane.live() || (done && !self.is_main(&pane.id)) {
                continue;
            }
            let mut id = pane.id.as_slice();
            let mut seen = HashSet::new();
            while self.live(id) && seen.insert(id) {
                self.keep.insert(id.to_vec());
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
        for (m, mission) in self.b.missions.iter().enumerate() {
            self.register(&mission.owner);
            if mission.status == b"done" {
                let t = if mission.done_time != 0.0 {
                    mission.done_time
                } else {
                    mission.updated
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
        let project = self.b.project.as_slice();
        let title = cat(&["Mission board · ".as_bytes(), project]);
        self.printer.line(&title, "1");
        self.pinned();
        if self.b.missing {
            self.printer.line(b"No mission records (M<N>.mission)", "");
        }
        self.missions(&expanded, project);
        self.unassigned();
    }
}

/// The whole `LIST_BOARD=1` output for one board.
pub fn render(b: &Board, opts: &Options) -> Vec<u8> {
    let mut index = HashMap::new();
    let mut panes = Vec::new();
    for pane in &b.panes {
        if !index.contains_key(pane.id.as_slice()) {
            index.insert(pane.id.as_slice(), panes.len());
            panes.push(pane);
        }
    }
    let mut r = Render {
        b,
        assigned: vec![false; panes.len()],
        panes,
        index,
        keep: b.keep.clone(),
        opts,
        printer: Printer::new(b.width, opts),
        order: Vec::new(),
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

    fn t(s: &str) -> Text {
        s.as_bytes().to_vec()
    }

    /// A tracked pane with the fields the board reads.
    fn pane(id: &str, name: &str, state: &str, parent: &str, activity: &str) -> Pane {
        Pane {
            id: t(id),
            name: t(name),
            perm: t("-"),
            state: t(state),
            parent: t(parent),
            activity: t(activity),
            waiting: t("-"),
            tracked: true,
            command_id: t("-"),
            ..Pane::default()
        }
    }

    fn agent(b: &mut Board, id: &str, project: &str, role: &str) {
        let agent = Agent {
            kind: t("claude"),
            model: t("opus"),
            project: t(project),
            role: t(role),
        };
        b.agents.insert(t(id), agent);
    }

    fn mission(id: &str, status: &str, owner: &str, live: bool, done_time: f64) -> Mission {
        Mission {
            id: t(id),
            title: t(&format!("Title {id}")),
            owner: t(owner),
            status: t(status),
            updated: 900.0,
            latest: t("latest"),
            done: t("shipped"),
            done_time,
            live,
            goal: t("goal"),
            ..Mission::default()
        }
    }

    fn new(project: &str, width: f64, missing: bool) -> Board {
        Board {
            project: t(project),
            width,
            missing,
            ..Board::default()
        }
    }

    fn board(b: &Board, opts: &Options) -> String {
        text(render(b, opts))
    }

    fn opts() -> Options {
        Options {
            now: 1000.0,
            ..Options::default()
        }
    }

    #[test]
    fn mission_tree_folds_done_children() {
        let mut lines = new("proj", 60.0, false);
        lines.panes = vec![
            pane("%1", "claude-proj-main", "idle", "-", "-"),
            pane("%2", "claude-proj-worker", "working", "%1", "busy"),
            pane("%3", "codex-proj-old", "done", "%1", "-"),
            pane("%3", "codex-proj-dup", "working", "-", "-"),
        ];
        agent(&mut lines, "%1", "proj", "main");
        agent(&mut lines, "%2", "proj", "worker");
        agent(&mut lines, "%3", "proj", "worker");
        lines
            .missions
            .push(mission("M1", "active", "claude-proj-main", true, 0.0));
        lines.root.insert(t("%2"), t("M1"));
        let log = |time, kind: &str, text: &str| LogLine {
            time,
            kind: t(kind),
            text: t(text),
        };
        let logs = vec![
            log(Some(940.0), "note", "sent  the  brief"),
            log(None, "", "plain"),
        ];
        lines.logs.insert(t("M1"), logs);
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
        let mut lines = new("proj", 24.0, false);
        lines.panes = vec![pane(
            "%2",
            "claude-proj-worker",
            "working",
            "-",
            "a long activity",
        )];
        agent(&mut lines, "%2", "proj", "worker");
        lines.helpers.insert(t("%2"), (t("2"), t("2")));
        assert_eq!(
            board(&lines, &opts()),
            "Mission board · proj\n\n▸ unassigned\n  ⠿ worker (2/2 agents)…\n"
        );
        let coloured = Options {
            color: true,
            spin: true,
            ..opts()
        };
        let mut wide = lines.clone();
        wide.width = 80.0;
        wide.helpers.clear();
        let out = board(&wide, &coloured);
        let want = "  \x1b[38;5;117m\x01\x1b[0m worker  \x1b[38;5;245mclaude · opus\x1b[0m";
        assert!(out.contains(want), "{out:?}");
    }

    #[test]
    fn done_missions_fold_after_three() {
        let mut lines = new("proj", 80.0, true);
        for (i, time) in [5.0, 7.0, 6.0, 1.0].into_iter().enumerate() {
            let m = mission(&format!("M{i}"), "done", "x", false, time);
            lines.missions.push(m);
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
        let mut lines = new("proj", 80.0, false);
        let m = mission("M1", "needs-decision", "claude-proj-a", false, 0.0);
        lines.missions.push(m);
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
}
