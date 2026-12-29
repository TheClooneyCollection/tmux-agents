//! Ordered pane projection and ownership walks for the picker.
use std::collections::{HashMap, HashSet};

type Bytes<'a> = &'a [u8];

#[derive(Default)]
pub struct Record(pub HashMap<Vec<u8>, Vec<u8>>);

impl Record {
    pub fn get(&self, key: &str) -> &[u8] {
        self.0.get(key.as_bytes()).map_or(b"", Vec::as_slice)
    }
}

#[derive(Clone, Copy)]
struct Pane<'a> {
    key: Bytes<'a>,
    name: Bytes<'a>,
    dead: bool,
    working: bool,
    parent: Bytes<'a>,
    hidden: bool,
    window: Bytes<'a>,
    aid: Bytes<'a>,
    tracked: bool,
    shell: bool,
    origin: Bytes<'a>,
    command: Bytes<'a>,
}

impl<'a> Pane<'a> {
    fn parse(row: &'a [String], prefix: &[u8]) -> Option<Self> {
        let col = |i: usize| row[i].as_bytes();
        row.get(25)?;
        Some(Self {
            key: col(1),
            name: col(2),
            dead: row[3] == "1",
            working: row[5] == "working",
            parent: col(6),
            hidden: col(7).starts_with(prefix),
            window: col(13),
            aid: col(14),
            tracked: row[22] == "1",
            shell: row[23] == "1",
            origin: col(24),
            command: col(25),
        })
    }
}

#[derive(Default)]
pub struct Graph<'a> {
    panes: Vec<Pane<'a>>,
    by_key: HashMap<Bytes<'a>, Pane<'a>>,
    by_id: HashMap<Bytes<'a>, Pane<'a>>,
    records: HashMap<Bytes<'a>, &'a Record>,
}

pub fn line(out: &mut Vec<u8>, cols: &[&[u8]]) {
    out.extend(cols.join(&b'\t'));
    out.push(b'\n');
}

#[derive(Default)]
pub struct Output<'a> {
    pub rows: Vec<u8>,
    pub paths: Vec<Bytes<'a>>,
    seen: HashSet<Bytes<'a>>,
}

impl<'a> Output<'a> {
    fn path(&mut self, path: Bytes<'a>) {
        if !path.is_empty() && self.seen.insert(path) {
            self.paths.push(path);
        }
    }
}

impl<'a> Graph<'a> {
    pub fn project(rows: &'a [Vec<String>], prefix: &[u8], out: &mut Output<'a>) -> Option<Self> {
        let mut graph = Self::default();
        for row in rows {
            let p = Pane::parse(row, prefix)?;
            out.rows.extend(row.join("\t").as_bytes());
            out.rows.push(b'\n');
            if !p.hidden {
                out.path(row[9].as_bytes());
            }
            if !graph.contains(p.key) {
                graph.panes.push(p);
                graph.by_key.insert(p.key, p);
                if p.aid != b"-" {
                    graph.by_id.insert(p.aid, p);
                }
            }
        }
        Some(graph)
    }

    pub fn contains(&self, key: &[u8]) -> bool {
        self.by_key.contains_key(key)
    }

    fn ancestors(&self, mut p: Pane<'a>) -> impl Iterator<Item = Pane<'a>> + '_ {
        let mut seen = HashSet::from([p.key]);
        std::iter::from_fn(move || {
            p = *self.by_key.get(p.parent)?;
            seen.insert(p.key).then_some(p)
        })
    }

    fn visible(&self, p: Pane<'a>) -> Pane<'a> {
        if !p.hidden {
            return p;
        }
        self.ancestors(p).find(|a| !a.hidden).unwrap_or(p)
    }

    fn window(&self, mut aid: Bytes<'a>) -> Bytes<'a> {
        let mut seen = HashSet::new();
        while !aid.is_empty() && seen.insert(aid) {
            if let Some(p) = self.by_id.get(aid) {
                return self.visible(*p).window;
            }
            let Some(r) = self.records.get(aid) else {
                break;
            };
            aid = r.get("parent");
        }
        b""
    }

    fn local(&self, target: &[u8]) -> HashSet<Bytes<'a>> {
        let mut children = HashMap::<_, Vec<_>>::new();
        let mut pending = vec![];
        for p in &self.panes {
            children.entry(p.parent).or_default().push(p.key);
            let orphan = p.shell && !self.contains(p.parent) && p.origin == target;
            if !target.is_empty() && (p.window == target || orphan) {
                pending.push(p.key);
            }
        }
        let mut found = HashSet::new();
        while let Some(key) = pending.pop() {
            if found.insert(key) {
                if let Some(more) = children.get(key) {
                    pending.extend_from_slice(more);
                }
            }
        }
        found
    }

    fn views(&self, target: &[u8], out: &mut Vec<u8>) {
        let local = self.local(target);
        let mut waits = HashMap::<_, Vec<u8>>::new();
        for child in &self.panes {
            if child.dead || child.shell || child.name == b"-" || !child.tracked || !child.working {
                continue;
            }
            for p in self.ancestors(*child) {
                if p.dead || p.shell || p.working {
                    break;
                }
                let names = waits.entry(p.key).or_default();
                if !names.is_empty() {
                    names.extend(b", ");
                }
                names.extend(child.name);
            }
        }
        for p in &self.panes {
            let flag = if local.contains(p.key) { b"1" } else { b"0" };
            let names = waits.get(p.key).map_or(&b""[..], Vec::as_slice);
            line(out, &[b"V", p.key, self.visible(*p).key, flag, names]);
        }
    }

    pub fn build(
        mut self,
        sessions: &'a [(Vec<u8>, Record)],
        commands: &'a [Record],
        current: &[u8],
        target: &[u8],
        all: bool,
        out: &mut Output<'a>,
    ) {
        let target = if target.is_empty() {
            self.by_key.get(current).map_or(target, |p| p.window)
        } else {
            target
        };
        self.views(target, &mut out.rows);
        self.records
            .extend(sessions.iter().map(|(id, r)| (id.as_slice(), r)));
        let scope = (!all).then_some(target);
        self.sessions(sessions, scope, out);
        self.commands(commands, scope, out);
    }

    fn sessions(
        &self,
        sessions: &'a [(Vec<u8>, Record)],
        scope: Option<&[u8]>,
        out: &mut Output<'a>,
    ) {
        for (id, r) in sessions {
            out.path(r.get("dir"));
            if r.get("launcher") == b"1"
                || r.get("id").is_empty()
                || self.by_id.contains_key(id.as_slice())
            {
                continue;
            }
            let parent = r.get("parent");
            if scope.is_some_and(|t| t.is_empty() || self.window(parent) != t) {
                continue;
            }
            let owner = self.by_id.get(parent).map(|p| p.name).unwrap_or_else(|| {
                self.records
                    .get(parent)
                    .map(|p| p.get("name"))
                    .into_iter()
                    .chain([r.get("parent_name")])
                    .find(|n| !n.is_empty())
                    .unwrap_or(b"-")
            });
            line(
                &mut out.rows,
                &[
                    b"R",
                    id,
                    r.get("closed"),
                    r.get("dir"),
                    r.get("name"),
                    owner,
                    r.get("worked"),
                    r.get("member"),
                ],
            );
        }
    }

    fn commands(&self, commands: &'a [Record], scope: Option<&[u8]>, out: &mut Output<'a>) {
        let live: HashSet<_> = self
            .panes
            .iter()
            .map(|p| p.command)
            .filter(|c| !c.is_empty() && *c != b"-")
            .collect();
        for r in commands {
            out.path(r.get("dir"));
            let parent = r.get("parent");
            let mut window = self.window(parent);
            if window.is_empty() {
                window = r.get("origin_window");
            }
            if live.contains(r.get("command_id"))
                || scope.is_some_and(|t| t.is_empty() || t != window)
            {
                continue;
            }
            let owner = self
                .by_id
                .get(parent)
                .map_or(r.get("parent_name"), |p| p.name);
            let owner = if owner.is_empty() { b"-" } else { owner };
            line(
                &mut out.rows,
                &[
                    b"C",
                    r.get("command_id"),
                    r.get("created"),
                    r.get("dir"),
                    r.get("name"),
                    owner,
                    r.get("command"),
                    r.get("status"),
                ],
            );
        }
    }
}
