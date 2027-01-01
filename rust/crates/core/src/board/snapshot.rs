//! One projected pane set shared by JSON and terminal boards.
mod crew;
mod forest;
mod terminal;

use super::model::{self, get, walk};
use super::render::{self, Board};
use crate::json::{self, Value};
use crate::mission::record::{decode, encode};
use std::collections::{BTreeMap as Map, BTreeSet as Set, HashSet};
pub use terminal::{selection, Options};

type Agents = Map<String, Value>;
type Names = Set<String>;
pub type Sessions = Map<String, Value>;

pub fn string(t: &str) -> Value {
    Value::String(t.into())
}
fn num(n: usize) -> Value {
    Value::from(n)
}
// Board timestamps may be wider than a machine integer.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Stamp(usize, String);
fn stamp(raw: &str) -> Stamp {
    let t = raw.trim_start_matches('0');
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        Stamp(1, "0".into())
    } else {
        Stamp(t.len(), t.into())
    }
}
/// The stamp of a string or number field.
fn stamp_of(v: &Value, k: &str) -> Stamp {
    stamp(&digits_of(v, k))
}
fn number(s: &str) -> usize {
    if s.bytes().all(|b| b.is_ascii_digit()) {
        s.parse().unwrap_or(0)
    } else {
        0
    }
}
pub fn object(fields: &[(&str, Value)]) -> Value {
    Value::Object(
        fields
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
    )
}
fn put(v: &mut Value, k: &str, x: Value) {
    let Value::Object(fields) = v else {
        unreachable!()
    };
    fields.insert(k.into(), x);
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
pub fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    get(v, k).map(text).unwrap_or_default()
}
/// A string or number field as text.
fn digits_of(v: &Value, k: &str) -> String {
    match get(v, k) {
        Some(Value::Number(n)) => n.to_string(),
        other => other.map(text).unwrap_or_default().to_owned(),
    }
}
pub fn items<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    if let Some(Value::Array(a)) = get(v, k) {
        a
    } else {
        &[]
    }
}
fn chain<'a>(agents: &'a Agents, p: &'a str) -> Vec<&'a str> {
    walk(p, |id| agents.get(id).map(|a| field(a, "parent")))
}

#[derive(Default)]
pub struct Snapshot {
    pub running: bool,
    pub width: usize,
    base: Board,
    pub paths: Map<String, Vec<String>>,
    original: Agents,
    agents: Agents,
    order: Vec<String>,
    rows: Map<String, Vec<String>>,
    excluded: Names,
    placement: Map<String, Names>,
    visible: Names,
}

pub struct Source {
    pub rows: Vec<Vec<String>>,
    pub hidden: HashSet<String>,
    pub width: String,
    pub prefix: String,
    pub running: bool,
}

fn agent(r: &[String], session: &Value, project: &str, running: bool) -> Value {
    let kind = get(session, "kind")
        .map(text)
        .unwrap_or_else(|| r[2].split('-').next().unwrap());
    object(&[
        ("pane", string(&r[1])),
        ("name", string(&r[2])),
        ("parent", string(&r[6])),
        ("activity", string(&r[8])),
        ("status", string(&model::status(r, running))),
        ("project", string(project)),
        ("kind", string(&model::clean(kind))),
        ("model", string(&model::model(field(session, "cli_args")))),
        ("role", string(&r[29])),
        ("mission", string(&r[30])),
    ])
}

impl Snapshot {
    pub fn new(
        src: Source,
        sessions: &Sessions,
        mut project: impl FnMut(&str) -> Result<String, String>,
    ) -> Result<Self, String> {
        let mut s = Self {
            running: src.running,
            width: number(&src.width),
            ..Self::default()
        };
        let hidden: Names = src
            .rows
            .iter()
            .filter(|r| src.hidden.contains(&r[1]) || src.hidden.contains(&r[13]))
            .map(|r| r[1].clone())
            .collect();
        for mut r in src.rows {
            if r[9].is_empty() {
                continue;
            }
            let p = r[1].clone();
            let parent = if hidden.contains(&r[6]) { "-" } else { &r[6] }.to_owned();
            if !hidden.contains(&p) {
                s.base.panes.push(terminal::pane(&r, &parent))
            }
            if r[2] == "-" || r[3] == "1" || r[23] == "1" {
                continue;
            }
            let name = match r[7].strip_prefix(&src.prefix) {
                Some(n) => n.into(),
                None => project(&r[9])?,
            };
            r.resize(31, String::new());
            let a = agent(
                &r,
                sessions.get(&r[14]).unwrap_or(&Value::Null),
                &name,
                s.running,
            );
            s.insert(r, a, hidden.contains(&p), &parent);
        }
        s.place();
        Ok(s)
    }

    fn insert(&mut self, r: Vec<String>, mut a: Value, hidden: bool, parent: &str) {
        let p = r[1].clone();
        self.original.insert(p.clone(), a.clone());
        if hidden {
            self.excluded.insert(r[2].clone());
        } else {
            put(&mut a, "parent", string(parent));
            if self.agents.insert(p.clone(), a).is_none() {
                self.order.push(p.clone())
            }
        }
        self.rows.insert(p, r);
    }
    fn place(&mut self) {
        for (p, a) in &self.original {
            self.paths
                .entry(field(a, "project").into())
                .or_default()
                .push(self.rows[p][9].clone());
        }
        for p in &self.order {
            let a = &self.agents[p];
            let groups: Names = chain(&self.original, p)
                .into_iter()
                .map(|q| field(&self.original[q], "project").into())
                .collect();
            let agent = ["kind", "model", "project", "role"].map(|k| encode(field(a, k)));
            let [kind, model, project, role] = agent;
            let id = encode(p);
            let agent = render::Agent {
                kind,
                model,
                project,
                role,
            };
            self.base.agents.insert(id.clone(), agent);
            let pairs = groups.iter().map(|g| (id.clone(), encode(g)));
            self.base.placement.extend(pairs);
            self.placement.insert(p.clone(), groups);
            if !self.running {
                self.visible.insert(p.clone());
            } else if matches!(
                field(a, "status"),
                "working" | "needs you" | "permission" | "message waiting"
            ) {
                self.visible
                    .extend(chain(&self.agents, p).into_iter().map(String::from));
            }
        }
        if self.running {
            let shown = |id: &[u8]| self.visible.contains(&decode(id));
            self.base.panes.retain(|p| shown(&p.id));
            self.base.agents.retain(|id, _| shown(id));
            self.base.placement.retain(|(id, _)| shown(id));
        }
    }

    fn filter(&self, name: &str, local: &Names, ms: Vec<Value>) -> Option<Vec<Value>> {
        if ms.is_empty()
            && self.paths.contains_key(name)
            && !self.placement.values().any(|g| g.contains(name))
        {
            return None;
        }
        if !self.running {
            return Some(ms);
        }
        let filtered: Vec<_> = ms
            .into_iter()
            .filter(|m| {
                field(m, "status") != "done"
                    && self.visible.iter().any(|p| {
                        let a = &self.agents[p];
                        field(a, "name") == field(m, "owner")
                            || local.contains(p) && field(a, "mission") == field(m, "id")
                    })
            })
            .collect();
        if filtered.is_empty()
            && !self
                .visible
                .iter()
                .any(|p| self.placement[p].contains(name))
        {
            return None;
        }
        Some(model::ordered(filtered))
    }

    pub fn board(
        &self,
        name: &str,
        repo: &str,
        ms: Vec<Value>,
        sessions: &Sessions,
        opt: &Options,
        mut project: impl FnMut(&str) -> Result<String, String>,
    ) -> Result<Option<(Value, Option<Board>)>, String> {
        let (local, original) = self.associations(name, &ms);
        let Some(mut ms) = self.filter(name, &local, ms) else {
            return Ok(None);
        };
        let mut tree = self.tree(&mut ms, &local, &original);
        for m in &mut ms {
            self.crew(m, name, &local, sessions, &mut tree.usage, &mut project)?;
        }
        let mut board = object(&[("project", string(name)), ("repo", string(repo))]);
        let mut frame = None;
        if opt.detailed {
            crew::shorten(
                name,
                &mut ms,
                self.visible
                    .iter()
                    .map(|p| field(&self.agents[p], "name").into())
                    .collect(),
            );
            put(&mut board, "agents", self.forest(name, &tree));
        } else {
            frame = Some(self.frame(name, &ms, &tree, opt));
        }
        put(&mut board, "missions", Value::Array(ms));
        Ok(Some((board, frame)))
    }
}

#[derive(Default)]
struct Tree {
    roots: Map<String, String>,
    attached: Map<String, String>,
    keep: Names,
    usage: Map<String, Value>,
}
