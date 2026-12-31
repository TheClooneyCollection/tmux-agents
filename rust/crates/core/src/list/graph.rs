//! Ordered pane projection and ownership walks for the picker.
use super::pane::Pane;
use std::collections::{HashMap, HashSet};

type Bytes<'a> = &'a [u8];

#[derive(Default)]
pub struct Record(pub HashMap<Vec<u8>, Vec<u8>>);

impl Record {
    pub fn get(&self, key: &str) -> &[u8] {
        self.0.get(key.as_bytes()).map_or(b"", Vec::as_slice)
    }
}

/// One pane's place in the tree: the pane the list shows for it, whether it
/// is in the target window's tree, and the working agents it waits on.
#[derive(Default)]
pub struct View<'a> {
    pub visible: Bytes<'a>,
    pub local: bool,
    pub waits: Vec<u8>,
}

/// A closed agent's session record the list can reopen.
pub struct Closed<'a> {
    pub id: Bytes<'a>,
    pub closed: Bytes<'a>,
    pub dir: Bytes<'a>,
    pub name: Bytes<'a>,
    pub owner: Bytes<'a>,
    pub worked: Bytes<'a>,
    pub member: bool,
}

/// A saved shell command that no live pane runs.
pub struct Command<'a> {
    pub id: Bytes<'a>,
    pub created: Bytes<'a>,
    pub dir: Bytes<'a>,
    pub name: Bytes<'a>,
    pub owner: Bytes<'a>,
    pub command: Bytes<'a>,
    pub status: Bytes<'a>,
}

/// What the picker lists: live panes in snapshot order with their views,
/// closed sessions, saved commands, and each directory's project.
#[derive(Default)]
pub struct Snapshot<'a> {
    pub panes: Vec<Pane<'a>>,
    pub views: HashMap<Bytes<'a>, View<'a>>,
    pub closed: Vec<Closed<'a>>,
    pub commands: Vec<Command<'a>>,
    /// Directories in first-seen order; [`Snapshot::projects`] names them.
    pub paths: Vec<Bytes<'a>>,
    pub projects: HashMap<Bytes<'a>, Vec<u8>>,
    seen: HashSet<Bytes<'a>>,
}

impl<'a> Snapshot<'a> {
    fn path(&mut self, path: Bytes<'a>) {
        if !path.is_empty() && self.seen.insert(path) {
            self.paths.push(path);
        }
    }

    /// The project of a directory, empty when it has none.
    pub fn project(&'a self, path: &[u8]) -> &'a [u8] {
        self.projects.get(path).map_or(b"", Vec::as_slice)
    }
}

#[derive(Default)]
pub struct Graph<'a> {
    prefix: Vec<u8>,
    panes: Vec<Pane<'a>>,
    by_key: HashMap<Bytes<'a>, Pane<'a>>,
    by_id: HashMap<Bytes<'a>, Pane<'a>>,
    records: HashMap<Bytes<'a>, &'a Record>,
}

impl<'a> Graph<'a> {
    /// The live panes of the projected rows, first row per pane kept.
    /// `prefix` marks hidden sessions.
    pub fn project(rows: &'a [Vec<String>], prefix: &[u8], out: &mut Snapshot<'a>) -> Self {
        let mut graph = Self {
            prefix: prefix.to_vec(),
            ..Self::default()
        };
        for p in rows.iter().filter_map(|row| Pane::parse(row)) {
            if !graph.hidden(&p) {
                out.path(p.path);
            }
            if !graph.contains(p.key) {
                graph.panes.push(p);
                graph.by_key.insert(p.key, p);
                if let Some(aid) = p.aid {
                    graph.by_id.insert(aid, p);
                }
            }
        }
        out.panes.clone_from(&graph.panes);
        graph
    }

    fn hidden(&self, p: &Pane) -> bool {
        p.session.starts_with(&self.prefix)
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
        if !self.hidden(&p) {
            return p;
        }
        self.ancestors(p).find(|a| !self.hidden(a)).unwrap_or(p)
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

    fn views(&self, target: &[u8], out: &mut HashMap<Bytes<'a>, View<'a>>) {
        let local = self.local(target);
        let mut waits = HashMap::<_, Vec<u8>>::new();
        for child in &self.panes {
            let busy = child.tracked && child.state == b"working";
            let Some(name) = child.name.filter(|_| !child.dead && !child.shell && busy) else {
                continue;
            };
            for p in self.ancestors(*child) {
                if p.dead || p.shell || p.state == b"working" {
                    break;
                }
                let names = waits.entry(p.key).or_default();
                if !names.is_empty() {
                    names.extend(b", ");
                }
                names.extend(name);
            }
        }
        for p in &self.panes {
            let view = View {
                visible: self.visible(*p).key,
                local: local.contains(p.key),
                waits: waits.remove(p.key).unwrap_or_default(),
            };
            out.insert(p.key, view);
        }
    }

    /// Views, closed sessions and saved commands for `target`'s window (the
    /// current pane's when empty), or every window when `all`.
    pub fn build(
        mut self,
        sessions: &'a [(Vec<u8>, Record)],
        commands: &'a [Record],
        current: &[u8],
        target: &[u8],
        all: bool,
        out: &mut Snapshot<'a>,
    ) {
        let target = if target.is_empty() {
            self.by_key.get(current).map_or(target, |p| p.window)
        } else {
            target
        };
        self.views(target, &mut out.views);
        self.records
            .extend(sessions.iter().map(|(id, r)| (id.as_slice(), r)));
        let scope = (!all).then_some(target);
        self.sessions(sessions, scope, out);
        self.commands(commands, scope, out);
    }

    fn owner(&self, parent: &[u8], r: &'a Record) -> Bytes<'a> {
        self.by_id
            .get(parent)
            .and_then(|p| p.name)
            .unwrap_or_else(|| {
                self.records
                    .get(parent)
                    .map(|p| p.get("name"))
                    .into_iter()
                    .chain([r.get("parent_name")])
                    .find(|n| !n.is_empty())
                    .unwrap_or(b"-")
            })
    }

    fn sessions(
        &self,
        sessions: &'a [(Vec<u8>, Record)],
        scope: Option<&[u8]>,
        out: &mut Snapshot<'a>,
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
            out.closed.push(Closed {
                id,
                closed: r.get("closed"),
                dir: r.get("dir"),
                name: r.get("name"),
                owner: self.owner(parent, r),
                worked: r.get("worked"),
                member: r.get("member").trim_ascii() == b"1",
            });
        }
    }

    fn commands(&self, commands: &'a [Record], scope: Option<&[u8]>, out: &mut Snapshot<'a>) {
        let live: HashSet<_> = self.panes.iter().filter_map(|p| p.command).collect();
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
            let owner = match self.by_id.get(parent) {
                Some(p) => p.name.unwrap_or(b"-"),
                None => r.get("parent_name"),
            };
            out.commands.push(Command {
                id: r.get("command_id"),
                created: r.get("created"),
                dir: r.get("dir"),
                name: r.get("name"),
                owner: if owner.is_empty() { b"-" } else { owner },
                command: r.get("command"),
                status: r.get("status"),
            });
        }
    }
}
