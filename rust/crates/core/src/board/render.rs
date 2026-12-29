//! The terminal mission board (`LIST_BOARD=1`) and the board hint
//! (`BOARD_HINT`), ported from the `board_*` half of
//! `bin/tmux-agents-list.awk`.
//!
//! The awk runs under `LC_ALL=C`: lengths and `substr` count bytes, and
//! fields that look numeric compare as numbers. Values the awk never set are
//! `None` here, because an unset awk value equals both `""` and `0`.

use crate::list::timefmt::{elapsed, field_is_one, looks_numeric, number, numeric};
use crate::list::width::{cells, fit, head};
use std::collections::{HashMap, HashSet};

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

const ELLIPSIS: &[u8] = "…".as_bytes();
const SPIN: &str = "spin";

/// awk `==` between two values that may be unset or numeric strings.
fn awk_eq(a: Option<&[u8]>, b: Option<&[u8]>) -> bool {
    match (a, b) {
        (None, None) => true,
        (None, Some(s)) | (Some(s), None) => {
            if looks_numeric(s) {
                number(s) == 0.0
            } else {
                s.is_empty()
            }
        }
        (Some(a), Some(b)) => {
            if looks_numeric(a) && looks_numeric(b) {
                number(a) == number(b)
            } else {
                a == b
            }
        }
    }
}

/// awk `>=` between two fields.
fn awk_ge(a: &[u8], b: &[u8]) -> bool {
    if looks_numeric(a) && looks_numeric(b) {
        number(a) >= number(b)
    } else {
        a >= b
    }
}

/// awk `index(hay, needle) != 0`.
fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// `"|" id "|"`, the awk's visited-list entry.
fn bar(id: &[u8]) -> Vec<u8> {
    [b"|", id, b"|"].concat()
}

fn spaces(n: i64) -> Vec<u8> {
    vec![b' '; n.max(0) as usize]
}

fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

/// One board's output lines: `board_segment`, `board_flush`, `board_wrap`.
struct Printer<'o> {
    width: i64,
    opts: &'o Options,
    parts: Vec<(Vec<u8>, &'static str)>,
    out: Vec<u8>,
}

impl<'o> Printer<'o> {
    /// A width under 2 means 80. Cell counts are whole, so a fractional
    /// width compares as its floor does.
    fn new(width: f64, opts: &'o Options) -> Self {
        let width = if width < 2.0 { 80.0 } else { width };
        Printer {
            width: width.floor() as i64,
            opts,
            parts: Vec::new(),
            out: Vec::new(),
        }
    }

    /// Controls become spaces before fitting.
    fn segment(&mut self, s: &[u8], style: &'static str) {
        let s = s
            .iter()
            .map(|&b| if b < 32 || b == 127 { b' ' } else { b })
            .collect();
        self.parts.push((s, style));
    }

    /// Fit the plain text once, then decorate the bytes that survive.
    fn flush(&mut self) {
        let text: Vec<u8> = self.parts.iter().flat_map(|(s, _)| s.clone()).collect();
        let fitted = fit(&text, self.width);
        let clipped = fitted != text;
        let mut remaining = fitted.len() - if clipped { ELLIPSIS.len() } else { 0 };
        for (part, mut style) in std::mem::take(&mut self.parts) {
            if remaining == 0 {
                break;
            }
            let mut part = part[..part.len().min(remaining)].to_vec();
            remaining -= part.len();
            if self.opts.color {
                if style == SPIN && self.opts.spin {
                    part = vec![1];
                }
                if style == SPIN {
                    style = "38;5;117";
                }
                if !style.is_empty() {
                    part = cat(&[b"\x1b[", style.as_bytes(), b"m", &part, b"\x1b[0m"]);
                }
            }
            self.out.extend_from_slice(&part);
        }
        if clipped {
            self.out.extend_from_slice(ELLIPSIS);
        }
        self.out.push(b'\n');
    }

    fn line(&mut self, s: &[u8], style: &'static str) {
        self.segment(s, style);
        self.flush();
    }

    /// Whole sequences per line, continuation lines indented under the
    /// prefix. On very narrow panes the prefix goes above the text.
    fn wrap(&mut self, prefix: &[u8], text: &[u8], style: &'static str) {
        let mut prefix = prefix.to_vec();
        let mut indent = cells(&prefix);
        if indent > self.width - 2 {
            self.wrap(b"", &prefix, style);
            prefix.clear();
            indent = 0;
        }
        let mut text = text;
        loop {
            let room = self.width - cells(&prefix);
            let part = head(text, room);
            self.line(&cat(&[&prefix, &part]), style);
            text = &text[part.len().min(text.len())..];
            prefix = spaces(indent);
            if text.is_empty() {
                break;
            }
        }
    }
}

/// The `BOARD_HINT` output: the hint wrapped to `columns` in style 2.
pub fn hint(text: &[u8], columns: &[u8], opts: &Options) -> Vec<u8> {
    let mut printer = Printer::new(number(columns), opts);
    printer.wrap(b"", text, "2");
    printer.out
}

struct Pane<'a> {
    id: &'a [u8],
    name: &'a [u8],
    dead: bool,
    perm: &'a [u8],
    state: &'a [u8],
    parent: &'a [u8],
    activity: &'a [u8],
    waiting: &'a [u8],
    tracked: bool,
    shell: bool,
    command_id: &'a [u8],
    command_status: &'a [u8],
}

impl<'a> Pane<'a> {
    fn live(&self) -> bool {
        self.name != b"-" && !self.name.is_empty() && !self.dead && !self.shell
    }

    /// The awk `live_status`: the shared list rank and status text.
    fn status(&self) -> (u8, &'a [u8]) {
        if !self.command_id.is_empty() && self.command_id != b"-" {
            (3, self.command_status)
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
        } else if self.state == b"needs_you" {
            (1, "◆ needs you".as_bytes())
        } else if self.state == b"idle" {
            (3, "○ idle".as_bytes())
        } else if self.state == b"done" {
            (4, "✓ done".as_bytes())
        } else {
            (2, "⠿ working".as_bytes())
        }
    }
}

/// The SGR parameters `color()` gives a status.
fn status_style(status: &[u8]) -> &'static str {
    match std::str::from_utf8(status).unwrap_or_default() {
        "⚠ permission" => "1;97;41",
        "◆ needs you" | "✉ message waiting" => "1;30;48;5;214",
        "⠿ working" => "38;5;117",
        "○ idle" | "↺ closed" => "38;5;244",
        "✓ done" => "38;5;114",
        _ => "38;5;240",
    }
}

struct Mission<'a> {
    id: &'a [u8],
    title: &'a [u8],
    owner: &'a [u8],
    status: &'a [u8],
    update: &'a [u8],
    latest: &'a [u8],
    done: &'a [u8],
    done_time: f64,
    history_count: f64,
    history_open: f64,
    live: f64,
    goal: &'a [u8],
    filtered: f64,
}

struct LogLine<'a> {
    time: Option<&'a [u8]>,
    kind: &'a [u8],
    text: Vec<u8>,
}

#[derive(Default)]
struct Board<'a> {
    panes: Vec<Pane<'a>>,
    index: HashMap<&'a [u8], usize>,
    project: Option<&'a [u8]>,
    width: f64,
    missing: Option<&'a [u8]>,
    missions: Vec<Mission<'a>>,
    placement: HashSet<Vec<u8>>,
    helpers: HashMap<&'a [u8], (&'a [u8], &'a [u8])>,
    keep: HashSet<Vec<u8>>,
    root: HashMap<&'a [u8], &'a [u8]>,
    logs: HashMap<&'a [u8], Vec<LogLine<'a>>>,
    kind: HashMap<&'a [u8], &'a [u8]>,
    model: HashMap<&'a [u8], &'a [u8]>,
    project_of: HashMap<&'a [u8], &'a [u8]>,
    role: HashMap<&'a [u8], &'a [u8]>,
}

/// awk records: split on newlines, with no empty record after a final one.
fn records(input: &[u8]) -> Vec<&[u8]> {
    if input.is_empty() {
        return Vec::new();
    }
    let input = input.strip_suffix(b"\n").unwrap_or(input);
    input.split(|&b| b == b'\n').collect()
}

/// The rest of `record` after its `n`th tab.
fn after_tabs(record: &[u8], n: usize) -> Option<&[u8]> {
    let mut at = 0;
    for _ in 0..n {
        at += record[at..].iter().position(|&b| b == b'\t')? + 1;
    }
    Some(&record[at..])
}

/// awk `$2 SUBSEP $3` array keys.
fn pair(a: &[u8], b: &[u8]) -> Vec<u8> {
    cat(&[a, b"\x1c", b])
}

fn parse_pane<'a>(field: impl Fn(usize) -> &'a [u8]) -> Pane<'a> {
    Pane {
        id: field(2),
        name: field(3),
        dead: field_is_one(field(4)),
        perm: field(5),
        state: field(6),
        parent: field(7),
        activity: field(9),
        waiting: field(13),
        tracked: field_is_one(field(23)),
        shell: field_is_one(field(24)),
        command_id: field(26),
        command_status: field(28),
    }
}

fn parse_mission<'a>(field: impl Fn(usize) -> &'a [u8]) -> Mission<'a> {
    Mission {
        id: field(2),
        title: field(3),
        owner: field(4),
        status: field(5),
        update: field(6),
        latest: field(8),
        done: field(9),
        done_time: number(field(10)),
        history_count: number(field(11)),
        history_open: number(field(12)),
        live: number(field(13)),
        goal: field(14),
        filtered: number(field(15)),
    }
}

/// An `L` row: time and kind only with a numeric time and six fields;
/// tabs in the text become two spaces.
fn parse_log<'a>(record: &'a [u8], nf: usize, field: impl Fn(usize) -> &'a [u8]) -> LogLine<'a> {
    let timed = numeric(field(3)) && nf >= 6;
    let rest = after_tabs(record, if timed { 5 } else { 2 });
    let mut text = Vec::new();
    for &c in rest.unwrap_or(record) {
        if c == b'\t' {
            text.extend_from_slice(b"  ");
        } else {
            text.push(c);
        }
    }
    LogLine {
        time: timed.then(|| field(3)),
        kind: field(5),
        text,
    }
}

fn parse(input: &[u8]) -> Board<'_> {
    let mut b = Board::default();
    for record in records(input) {
        let f: Vec<&[u8]> = record.split(|&c| c == b'\t').collect();
        let field = |i: usize| f.get(i - 1).copied().unwrap_or_default();
        let id = field(2);
        match field(1) {
            // Only the first row of a pane counts.
            b"P" if !b.index.contains_key(id) => {
                b.index.insert(id, b.panes.len());
                b.panes.push(parse_pane(field));
            }
            b"B" => {
                b.project = Some(id);
                b.width = number(field(3));
                b.missing = Some(field(4));
            }
            b"M" => b.missions.push(parse_mission(field)),
            b"G" => {
                b.placement.insert(pair(id, field(3)));
            }
            b"H" => {
                b.helpers.insert(id, (field(3), field(4)));
            }
            b"F" => {
                b.keep.insert(id.to_vec());
            }
            b"T" => {
                b.root.insert(id, field(3));
            }
            b"L" => b
                .logs
                .entry(id)
                .or_default()
                .push(parse_log(record, f.len(), field)),
            b"A" => {
                b.kind.insert(id, field(3));
                b.model.insert(id, field(4));
                b.project_of.insert(id, field(5));
                b.role.insert(id, field(6));
            }
            _ => {}
        }
    }
    b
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

    fn done_summary(&mut self, count: i64, depth: i64) {
        if count != 0 {
            let text = cat(&[&spaces(depth * 2 + 2), format!("✓ {count} done").as_bytes()]);
            self.printer.line(&text, "2");
        }
    }

    /// `board_tree`: prints kept nodes and returns how many were folded.
    fn tree(&mut self, p: usize, depth: i64, visited: &[u8], unassigned: bool) -> i64 {
        let id = self.b.panes[p].id;
        if contains(visited, &bar(id)) || self.assigned[p] {
            return 0;
        }
        let visited = cat(&[visited, &bar(id)]);
        self.assigned[p] = true;
        let show = self.b.keep.contains(id) || self.opts.show_done;
        if show {
            self.node(p, depth);
        }
        let mut hidden = 0;
        for j in 0..self.order.len() {
            let child = self.order[j];
            let c = &self.b.panes[child];
            if !c.live()
                || !awk_eq(Some(c.parent), Some(id))
                || (unassigned && !self.in_project(c.id))
            {
                continue;
            }
            // Each mission root is rendered separately, never inside its parent tree.
            if self.rooted(c.id) {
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
    fn node_status(&self, pane: &Pane<'a>) -> (&'a [u8], &'a [u8], &'static str) {
        let (_, mut status) = pane.status();
        let running = matches!(self.opts.view.as_slice(), b"running" | b"current-running");
        if running
            && pane.perm == b"-"
            && pane.waiting == b"-"
            && !matches!(pane.state, b"working" | b"needs_you" | b"idle" | b"done")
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

    fn node(&mut self, p: usize, depth: i64) {
        let pane = &self.b.panes[p];
        let id = pane.id;
        let short = self.short.get(pane.name).cloned().unwrap_or_default();
        let (glyph, status, style) = self.node_status(pane);
        let activity = pane.activity;
        let helpers = self.b.helpers.get(id).copied();
        let kind = self.b.kind.get(id).copied().unwrap_or_default();
        let model = self.b.model.get(id).copied().unwrap_or_default();

        let pr = &mut self.printer;
        pr.segment(&spaces(depth * 2 + 2), "");
        pr.segment(glyph, if status == b"working" { SPIN } else { style });
        pr.segment(&cat(&[b" ", &short]), "");
        if let Some((count, limit)) = helpers {
            let full = awk_ge(count, limit);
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
    fn loose(&self, p: usize) -> bool {
        let pane = &self.b.panes[p];
        pane.live() && self.in_project(pane.id) && !self.assigned[p]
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

    fn pinned(&mut self) {
        let mut pinned = false;
        for j in 0..self.order.len() {
            let p = self.order[j];
            let id = self.b.panes[p].id;
            let main = self.b.panes[p].live() && self.in_project(id) && self.is_main(id);
            if main && !self.rooted(id) {
                if !pinned {
                    pinned = true;
                    self.printer.line(b"", "");
                    self.printer.line("▸ pinned".as_bytes(), "1;38;5;180");
                }
                self.tree(p, 0, b"", true);
            }
        }
    }

    /// Shown missions in record order, then one line for the folded ones.
    fn missions(&mut self, expanded: &[bool], project: &[u8]) {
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

    fn unassigned(&mut self) {
        if self.order.iter().any(|&p| self.loose(p)) {
            self.printer.line(b"", "");
            self.printer.line("▸ unassigned".as_bytes(), "1;38;5;180");
        }
        // Roots first, then any remaining cyclic/orphan graph components.
        let mut hidden = 0;
        for j in 0..self.order.len() {
            let p = self.order[j];
            if self.loose(p) && !self.in_project(self.b.panes[p].parent) {
                hidden += self.tree(p, 0, b"", true);
            }
        }
        for j in 0..self.order.len() {
            let p = self.order[j];
            if self.loose(p) {
                hidden += self.tree(p, 0, b"", true);
            }
        }
        self.done_summary(hidden, 0);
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

    fn mission_header(&mut self, m: usize, project: &[u8]) {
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
    fn mission_notes(&mut self, m: usize) {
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
    fn mission_logs(&mut self, m: usize) {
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

    fn mission_tree(&mut self, m: usize) {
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
