use super::*;

fn member<'a>(
    crew: &'a mut Agents,
    name: &str,
    first: Stamp<'_>,
    last: Stamp<'_>,
) -> &'a mut Value {
    let c = crew.entry(name.into()).or_insert_with(|| {
        object(&[
            ("name", string(name)),
            ("role", string("")),
            ("kind", string("")),
            ("status", string("gone")),
            ("first", num(0)),
            ("last", num(0)),
            ("entries", num(0)),
            ("activity", string("")),
        ])
    });
    let old = stamp(field(c, "first"));
    if first.1 != "0" && (old.1 == "0" || first < old) {
        put(c, "first", Value::Number(first.1.into()))
    }
    if last > stamp(field(c, "last")) {
        put(c, "last", Value::Number(last.1.into()))
    }
    c
}

fn interface(a: &Value, m: &Value) -> bool {
    field(a, "role") == "interface"
        || (field(a, "name") == field(m, "owner")
            && field(a, "role").is_empty()
            && field(a, "name").split('-').any(|w| w == "interface"))
}

pub(super) fn capacity(c: &mut Value, m: &Value) {
    for key in ["helpers", "helper_limit"] {
        put(c, key, get(m, key).unwrap().clone())
    }
}
fn identity(c: &mut Value, a: &Value) {
    for key in ["kind", "role"] {
        put(c, key, string(field(a, key)))
    }
}
fn history(m: &Value) -> Agents {
    let mut crew = Agents::new();
    for e in items(m, "entries") {
        let time = stamp(field(e, "time"));
        let c = member(&mut crew, field(e, "author"), time, time);
        if time == stamp(field(c, "last")) {
            put(c, "activity", string(field(e, "text")))
        }
        put(c, "entries", num(number(field(c, "entries")) + 1));
    }
    crew
}
fn request(e: &Value) -> bool {
    ["needs-decision", "decision-request"].iter().any(|k| {
        field(e, "kind") == *k
            || field(e, "text")
                .strip_prefix(k)
                .is_some_and(|t| t.starts_with([':', ' ']))
    })
}

impl Snapshot {
    pub(super) fn crew(
        &self,
        m: &mut Value,
        name: &str,
        local: &Names,
        sessions: &Sessions,
        usage: &mut Map<String, Value>,
        project: &mut impl FnMut(&str) -> Result<String, String>,
    ) -> Result<(), String> {
        let mut crew = history(m);
        for r in sessions.values() {
            let dir = field(r, "dir");
            if field(r, "mission") == field(m, "id")
                && !field(r, "name").is_empty()
                && !dir.is_empty()
                && project(dir)? == name
            {
                let c = member(
                    &mut crew,
                    field(r, "name"),
                    stamp(field(r, "started")),
                    stamp(field(r, "closed")),
                );
                identity(c, r);
            }
        }
        self.live(m, name, local, &mut crew, usage);
        for c in crew.values_mut() {
            if interface(c, m) {
                capacity(c, m)
            }
        }
        put(m, "crew", Value::Array(crew.into_values().collect()));
        let needs = model::mission_needs(m, &Value::Null);
        put(m, "needs_you", Value::Bool(needs));
        if needs {
            if let Some(e) = items(m, "entries").iter().rev().find(|e| request(e)) {
                put(m, "ask", string(field(e, "text")));
            }
        }
        Ok(())
    }

    fn live(
        &self,
        m: &Value,
        name: &str,
        local: &Names,
        crew: &mut Agents,
        usage: &mut Map<String, Value>,
    ) {
        for (p, a) in &self.agents {
            let row = &self.rows[p];
            let tagged = local.contains(p) && field(a, "mission") == field(m, "id");
            let n = field(a, "name");
            if tagged || (field(a, "project") == name && crew.contains_key(n)) {
                let c = member(crew, n, stamp(&row[20]), stamp(&row[15]));
                identity(c, a);
                let status = match field(a, "status") {
                    "permission" => "needs you",
                    "message waiting" => "working",
                    "-" => "idle",
                    s => s,
                };
                put(
                    c,
                    "status",
                    string(if row[5] == "needs_you" {
                        "needs you"
                    } else {
                        status
                    }),
                );
                let act = field(a, "activity");
                put(c, "activity", string(if act == "-" { "" } else { act }));
            }
            if local.contains(p)
                && interface(a, m)
                && (tagged || (n == field(m, "owner") && !usage.contains_key(p)))
            {
                let mut cap = object(&[]);
                capacity(&mut cap, m);
                usage.insert(p.clone(), cap);
            }
        }
    }
}

pub(super) fn shorten(name: &str, ms: &mut [Value], mut names: Names) {
    let many = ms.iter().filter(|m| field(m, "status") == "done").count() > 1;
    for m in ms.iter_mut() {
        if many && field(m, "status") == "done" && field(m, "done_time") == "0" {
            put(
                m,
                "updated",
                Value::Number(stamp(field(m, "updated")).1.into()),
            );
        }
        names.insert(field(m, "owner").into());
        names.extend(items(m, "crew").iter().map(|c| field(c, "name").into()));
    }
    let prefix = format!("{}-", if name == "home" { "~" } else { name });
    let mut counts = Map::new();
    let mut labels = Map::new();
    for n in &names {
        let short = n
            .split_once('-')
            .filter(|(k, _)| !k.is_empty())
            .map_or(n.as_str(), |(_, s)| s);
        let label = short.strip_prefix(&prefix).unwrap_or(n);
        labels.insert(n.as_str(), label);
        *counts.entry(label).or_insert(0) += 1;
    }
    for m in ms {
        for (key, from, to) in [
            ("crew", "name", "short"),
            ("entries", "author", "short_author"),
        ] {
            let Some(Value::Array(mut rows)) = get(m, key).cloned() else {
                continue;
            };
            for r in &mut rows {
                let n = field(r, from);
                let label = labels[n];
                put(r, to, string(if counts[label] > 1 { n } else { label }));
            }
            put(m, key, Value::Array(rows));
        }
    }
}
