use super::*;

fn owner<'a>(agents: &'a Agents, m: &Value) -> Option<&'a String> {
    agents
        .iter()
        .find(|(_, a)| field(a, "name") == field(m, "owner"))
        .map(|(p, _)| p)
}
fn untagged(a: &Value) -> bool {
    field(a, "role") != "main" && field(a, "mission").is_empty()
}

impl Snapshot {
    pub(super) fn associations(&self, name: &str, ms: &[Value]) -> (Names, Map<String, String>) {
        let mut original = Map::new();
        for m in ms.iter().filter(|m| field(m, "status") != "done") {
            let id = field(m, "id");
            let mut tagged: Vec<_> = self
                .original
                .iter()
                .filter(|(_, a)| field(a, "project") == name && field(a, "mission") == id)
                .map(|(p, _)| p)
                .collect();
            if tagged.is_empty() {
                tagged.extend(owner(&self.original, m).filter(|p| untagged(&self.original[*p])));
            }
            for p in tagged {
                original.entry(p.clone()).or_insert_with(|| id.to_owned());
            }
        }
        let mut local = Names::new();
        for (p, a) in &self.agents {
            if field(a, "project") == name {
                local.insert(p.clone());
                continue;
            }
            let tag = field(a, "mission");
            if tag.is_empty() {
                continue;
            }
            let mut crossed = false;
            for q in chain(&self.original, p) {
                let other = field(&self.original[q], "mission");
                if !other.is_empty() && tag != other {
                    break;
                }
                crossed |= !self.agents.contains_key(q);
                if let Some(id) = original.get(q) {
                    if crossed && id == tag {
                        local.insert(p.clone());
                    }
                    break;
                }
            }
        }
        (local, original)
    }

    fn roots(
        &self,
        ms: &mut [Value],
        local: &Names,
        original: &Map<String, String>,
    ) -> Map<String, String> {
        let mut roots = Map::new();
        for m in ms {
            let owner = owner(&self.agents, m);
            let mut tagged: Vec<_> = local
                .iter()
                .filter(|p| field(&self.agents[*p], "mission") == field(m, "id"))
                .collect();
            put(m, "owner_live", Value::Bool(owner.is_some()));
            put(m, "tagged_live", Value::Bool(!tagged.is_empty()));
            if field(m, "status") == "done" {
                continue;
            }
            let id = field(m, "id");
            if let Some(p) = owner {
                if untagged(&self.agents[p])
                    && (tagged.is_empty() || original.get(p).is_some_and(|o| o == id))
                {
                    tagged.push(p)
                }
            }
            for p in tagged {
                if self.visible.contains(p) {
                    roots.entry(p.clone()).or_insert_with(|| id.to_owned());
                }
            }
        }
        for p in roots.keys().cloned().collect::<Vec<_>>() {
            let ancestor = chain(&self.agents, &p)
                .into_iter()
                .skip(1)
                .find_map(|q| roots.get(q));
            if ancestor == roots.get(&p) {
                roots.remove(&p);
            }
        }
        roots
    }

    pub(super) fn tree(
        &self,
        ms: &mut [Value],
        local: &Names,
        original: &Map<String, String>,
    ) -> Tree {
        let roots = self.roots(ms, local, original);
        let mut attached = Map::new();
        let mut last: Map<&str, &String> = Map::new();
        let mut active = Set::new();
        for p in self.order.iter().filter(|p| self.visible.contains(*p)) {
            let Some(id) = chain(&self.agents, p)
                .into_iter()
                .find_map(|q| roots.get(q))
            else {
                continue;
            };
            attached.insert(p.clone(), id.clone());
            if field(&self.agents[p], "status") != "done" {
                active.insert(id.as_str());
            } else if last
                .get(id.as_str())
                .is_none_or(|q| stamp(&self.rows[p][15]) > stamp(&self.rows[*q][15]))
            {
                last.insert(id, p);
            }
        }
        let keep = last
            .into_iter()
            .filter(|(id, _)| !active.contains(id))
            .map(|(_, p)| p.clone())
            .collect();
        Tree {
            roots,
            attached,
            keep,
            usage: Map::new(),
        }
    }

    pub(super) fn forest(&self, name: &str, tree: &Tree) -> Value {
        let included: Names = self
            .visible
            .iter()
            .filter(|p| tree.attached.contains_key(*p) || self.placement[*p].contains(name))
            .cloned()
            .collect();
        let mut children: Map<&str, Vec<&str>> = Map::new();
        for p in &included {
            let parent = field(&self.agents[p], "parent");
            let key = if included.contains(parent) && !tree.roots.contains_key(p) {
                parent
            } else {
                ""
            };
            children.entry(key).or_default().push(p);
        }
        let mut seen = Names::new();
        let roots = children
            .get("")
            .into_iter()
            .flatten()
            .copied()
            .chain(included.iter().map(String::as_str));
        Value::Array(
            roots
                .filter_map(|p| self.branch(p, tree, &children, &mut seen))
                .collect(),
        )
    }

    fn branch(
        &self,
        p: &str,
        tree: &Tree,
        children: &Map<&str, Vec<&str>>,
        seen: &mut Names,
    ) -> Option<Value> {
        if !seen.insert(p.into()) {
            return None;
        }
        let mut a = self.agents[p].clone();
        if let Some(m) = tree.usage.get(p) {
            crew::capacity(&mut a, m)
        }
        put(
            &mut a,
            "board_mission",
            string(tree.attached.get(p).map_or("", String::as_str)),
        );
        put(&mut a, "keep_done", Value::Bool(tree.keep.contains(p)));
        let kids = children
            .get(p)
            .into_iter()
            .flatten()
            .filter_map(|q| self.branch(q, tree, children, seen))
            .collect();
        put(&mut a, "children", Value::Array(kids));
        Some(a)
    }
}

impl Snapshot {
    pub fn extra(&self, dirs: &Names) -> Vec<Value> {
        let roots: Names = self
            .visible
            .iter()
            .filter_map(|p| {
                let a = &self.agents[p];
                (!self.visible.contains(field(a, "parent"))).then(|| field(a, "project").into())
            })
            .collect();
        roots
            .difference(dirs)
            .map(|name| {
                object(&[
                    ("project", string(name)),
                    ("repo", string("")),
                    ("missions", Value::Array(vec![])),
                    ("agents", self.forest(name, &Tree::default())),
                ])
            })
            .collect()
    }
}
