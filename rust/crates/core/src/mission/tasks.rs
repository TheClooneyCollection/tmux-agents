mod args;

use super::claim::claim;
use super::cli::{valid, Args, Result};
pub use args::{diagnostic, parse};
use std::collections::HashMap;
pub type Live = HashMap<String, String>;
pub fn registration(raw: &str) -> Live {
    raw.split('\n')
        .filter_map(|line| {
            let ["0", aid, name] = line.split('\t').collect::<Vec<_>>()[..] else {
                return None;
            };
            (!name.is_empty()
                && aid.len() == 13
                && aid.starts_with('a')
                && aid[1..]
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')))
            .then(|| (name.into(), aid.into()))
        })
        .collect()
}

#[derive(Default, Debug)]
pub struct Task {
    pub tid: String,
    pub state: String,
    pub aid: String,
    pub holder: String,
    pub needs: String,
    pub size: String,
    pub doc: String,
    pub title: String,
    pub claimed: String,
    pub updated: String,
}
pub fn read(raw: &str) -> Result<Vec<Task>> {
    let mut rows = Vec::new();
    for line in raw.split_terminator('\n') {
        let [tid, state, aid, holder, needs, size, doc, title, claimed, updated] =
            line.split('\t').collect::<Vec<_>>()[..]
        else {
            return Err("invalid mission task record".into());
        };
        if !matches!(state, "open" | "claimed" | "done") || rows.iter().any(|t: &Task| t.tid == tid)
        {
            return Err("invalid mission task record".into());
        }
        rows.push(Task {
            tid: tid.into(),
            state: state.into(),
            aid: aid.into(),
            holder: holder.into(),
            needs: needs.into(),
            size: size.into(),
            doc: doc.into(),
            title: title.into(),
            claimed: claimed.into(),
            updated: updated.into(),
        });
    }
    Ok(rows)
}
pub fn encode(tasks: &[Task]) -> String {
    let mut out = String::new();
    for t in tasks {
        out.push_str(
            &[
                &t.tid[..],
                &t.state,
                &t.aid,
                &t.holder,
                &t.needs,
                &t.size,
                &t.doc,
                &t.title,
                &t.claimed,
                &t.updated,
            ]
            .join("\t"),
        );
        out.push('\n')
    }
    out
}
pub fn list(tasks: &[Task], a: &Args, live: &Live, env_id: &str) -> Result<String> {
    let mine = if a.has("--from") {
        live.get(a.get("--from")).map_or("", String::as_str)
    } else {
        env_id
    };
    let filter = a.get("filter");
    if filter == "mine" && mine.is_empty() {
        return Err("--mine needs a registered agent".into());
    }
    let mut out = String::new();
    for t in tasks {
        if match filter {
            "mine" => t.state != "claimed" || t.aid != mine,
            "" => false,
            _ => filter != t.state,
        } {
            continue;
        }
        let mut holder = t.holder.clone();
        if t.state == "claimed" && !live.values().any(|id| id == &t.aid) {
            holder.push_str(" (holder gone)")
        }
        let row = [&t.tid[..], &t.state, &holder, &t.needs, &t.size, &t.title];
        out.push_str(&if a.has("--tsv") {
            row.join("\t")
        } else {
            row.map(|s| if s.is_empty() { "-" } else { s }).join("  ")
        });
        out.push('\n')
    }
    Ok(out)
}
fn key(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(['.', '-'])
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
}
fn define(
    rows: &mut Vec<Task>,
    now: &str,
    tid: &str,
    title: &str,
    needs: &str,
    size: &str,
    doc: &str,
) -> Result<()> {
    let deps: Vec<_> = if needs.is_empty() {
        vec![]
    } else {
        needs.split(',').map(str::trim).collect()
    };
    if !key(tid)
        || title.trim().is_empty()
        || !matches!(size, "" | "S" | "M" | "L")
        || deps.iter().any(|x| !key(x))
    {
        return Err(format!("invalid task definition for {tid}").into());
    }
    valid(title, "title")?;
    valid(doc, "doc")?;
    let i = rows.iter().position(|t| t.tid == tid).unwrap_or_else(|| {
        rows.push(Task {
            tid: tid.into(),
            state: "open".into(),
            ..Task::default()
        });
        rows.len() - 1
    });
    let t = &mut rows[i];
    t.title = title.into();
    t.needs = deps.join(",");
    t.size = size.into();
    t.doc = doc.into();
    t.updated = now.into();
    Ok(())
}
pub fn import(rows: &mut Vec<Task>, now: &str, files: Vec<(String, String)>) -> Result<String> {
    let mut names = vec![];
    for (doc, raw) in files {
        let raw = raw.replace("\r\n", "\n");
        let heading = raw
            .split('\n')
            .filter_map(|l| l.strip_prefix("# ")?.split_once(": "))
            .find(|(id, title)| !id.is_empty() && !id.contains(':') && !title.is_empty());
        let needs = raw
            .split('\n')
            .find_map(|l| l.strip_prefix("- Depends on: "));
        let size = raw
            .split('\n')
            .filter_map(|l| l.strip_prefix("- Size: "))
            .find(|s| matches!(*s, "S" | "M" | "L"));
        let err = || format!("invalid or duplicate task in {doc}");
        let (Some((id, title)), Some(needs), Some(size)) = (heading, needs, size) else {
            return Err(err().into());
        };
        if names.iter().any(|v| v == id) {
            return Err(err().into());
        }
        let deps = match needs.trim() {
            "nothing" | "none" => "",
            v => v,
        };
        define(rows, now, id, title, deps, size, &doc)?;
        names.push(id.to_string());
    }
    if names.is_empty() {
        return Err("no task files found".into());
    }
    Ok(names.join(", "))
}
/// `task add`: a new task under `--task` or the next free `T<n>`.
fn add(rows: &mut Vec<Task>, a: &Args, author: &str, now: &str) -> Result<(String, String)> {
    let id = if a.has("--task") {
        a.get("--task").to_string()
    } else {
        let mut ids = super::record::Sequence::default();
        for n in rows.iter().filter_map(|t| t.tid.strip_prefix('T')) {
            ids.reserve(n)
        }
        format!("T{}", ids.successor())
    };
    if rows.iter().any(|t| t.tid == id) {
        return Err(format!("task {id} already exists").into());
    }
    define(
        rows,
        now,
        &id,
        a.args[1],
        a.get("--needs"),
        a.get("--size"),
        a.get("--doc"),
    )?;
    Ok((id.clone(), format!("task {id} added by {author}")))
}

/// `task done` and `task release` on a claimed task.
fn finish(
    rows: &mut [Task],
    a: &Args,
    author: &str,
    owner: &str,
    now: &str,
    live: impl FnOnce() -> Live,
) -> Result<(String, String)> {
    let id = a.args[1];
    let t = rows
        .iter_mut()
        .find(|t| t.tid == id && t.state == "claimed")
        .ok_or_else(|| format!("task {id} is not claimed"))?;
    if a.has("--from") && author != owner && live().get(author) != Some(&t.aid) {
        return Err(format!("task {id} held by {}", t.holder).into());
    }
    t.updated = now.into();
    let verb = if a.command == "done" {
        t.state = "done".into();
        "done"
    } else {
        t.state = "open".into();
        t.holder.clear();
        t.aid.clear();
        t.claimed.clear();
        "released"
    };
    let mut body = format!("task {id} {verb} by {author}");
    if let Some(text) = a.args.get(2).filter(|v| !v.is_empty()) {
        body.push_str(": ");
        body.push_str(text)
    }
    Ok((String::new(), body))
}

pub fn change(
    rows: &mut Vec<Task>,
    a: &Args,
    author: &str,
    owner: &str,
    now: &str,
    live: impl FnOnce() -> Live,
) -> Result<(String, String)> {
    match a.command {
        "add" => add(rows, a, author, now),
        "claim" => claim(
            rows,
            a.args.get(1).copied(),
            author,
            live().get(author).map_or("", String::as_str),
            now,
        ),
        _ => finish(rows, a, author, owner, now, live),
    }
}
