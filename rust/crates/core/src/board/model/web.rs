//! Web board scopes built from cached models.
use super::agents::attention_count;
use super::value::{get, items, num, obj, s, set, text};
use super::Record;
use crate::json::Value;

fn object(v: &Value) -> Record {
    match v {
        Value::Object(f) => f.clone(),
        _ => Record::new(),
    }
}

/// The start project's board from `--projects`, or its own current board.
fn current_boards(all: &[Value], current_projects: &[Value]) -> Vec<Value> {
    let names: Vec<_> = current_projects
        .iter()
        .take(1)
        .map(|p| get(p, "project"))
        .collect();
    let boards: Vec<Value> = all
        .iter()
        .filter(|p| names.contains(&get(p, "project")))
        .cloned()
        .collect();
    // Only existing mission directories appear in --projects;
    // a start project without one keeps its own current board.
    if boards.is_empty() {
        return current_projects.iter().take(1).cloned().collect();
    }
    boards
}

/// Projects with missions or agents, with their active and attention counts.
fn project_index(all: &[Value]) -> Vec<Value> {
    all.iter()
        .filter(|p| !items(get(p, "missions")).is_empty() || !items(get(p, "agents")).is_empty())
        .map(|p| {
            let missions = items(get(p, "missions"));
            let active = missions
                .iter()
                .filter(|m| text(get(m, "status")) != "done")
                .count();
            let project = get(p, "project").cloned().unwrap_or(Value::Null);
            let needs = num(attention_count(p));
            obj(&[
                ("project", project),
                ("active", num(active)),
                ("needs_you", needs),
            ])
        })
        .collect()
}

/// Build a requested scope from cached `[projects, current, running]`
/// models without changing them.
pub fn web_view(view: &str, name: &str, values: &[Value], taken: f64, stale: bool) -> Value {
    let (projects, current) = (&values[0], &values[1]);
    let all = items(get(projects, "projects"));
    let current_projects = items(get(current, "projects"));
    let mut data = object(if view != "running" {
        projects
    } else {
        &values[2]
    });
    if view == "current" {
        let boards = current_boards(all, current_projects);
        data = object(projects);
        set(&mut data, "view", s("current"));
        set(&mut data, "projects", Value::Array(boards));
    }
    set(&mut data, "snapshot_time", num(taken.trunc() as i64));
    set(&mut data, "stale", Value::Bool(stale));
    let start = current_projects
        .first()
        .and_then(|p| get(p, "project"))
        .cloned();
    set(&mut data, "start_project", start.unwrap_or_else(|| s("")));
    let index = project_index(all);
    let without = all.len() - index.len();
    set(&mut data, "project_index", Value::Array(index));
    set(&mut data, "projects_without_missions", num(without));
    if view == "project" {
        set(&mut data, "view", s(view));
        let named: Vec<Value> = all
            .iter()
            .filter(|p| get(p, "project") == Some(&s(name)))
            .cloned()
            .collect();
        let known = !named.is_empty();
        set(&mut data, "projects", Value::Array(named));
        set(&mut data, "known", Value::Bool(known));
    }
    Value::Object(data)
}
