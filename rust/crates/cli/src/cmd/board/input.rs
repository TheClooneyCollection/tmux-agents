use super::*;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use ta_store::registry as reg;
use ta_tmux::ports::Board;

pub(super) fn source(b: &mut dyn Board, state: &Path, req: &Request) -> Result<Source, String> {
    let unreadable = |_| "cannot read pane snapshot".to_owned();
    let rows = b
        .pane_rows(state, &model::projection())
        .map_err(unreadable)?;
    if rows.iter().any(|r| r.len() < 28) {
        return Err("cannot read pane snapshot".into());
    }
    let hidden = model::hidden_locations(&rows, &|args| b.probe(args))?;
    let pane = b.var("TMUX_PANE").unwrap_or_default();
    let width = req
        .columns
        .clone()
        .or_else(|| {
            rows.iter()
                .find(|r| r[1] == pane)
                .and_then(|r| r.get(28).cloned())
        })
        .unwrap_or_else(|| b.var("COLUMNS").unwrap_or_else(|| "80".into()));
    let prefix = format!("{}-", req.prefix);
    Ok(Source {
        rows,
        hidden,
        width,
        prefix,
        running: matches!(req.view.as_str(), "running" | "current-running"),
    })
}

pub(super) fn files(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    paths.sort();
    paths
}
pub(super) fn sessions(state: &Path) -> Sessions {
    let mut sessions = Sessions::new();
    for path in files(&state.join("sessions")) {
        let id = name(&path);
        if !id.strip_prefix('a').is_some_and(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        }) {
            continue;
        }
        let raw = fs::read(&path).unwrap_or_default();
        let mut fields = reg::Map::new();
        for (k, v) in ta_core::kv::any_fields(&raw) {
            reg::put(&mut fields, &decode(&k), string(&decode(&v)));
        }
        sessions.insert(id, Value::Object(fields));
    }
    sessions
}

pub(super) fn project(b: &dyn Board, cache: &mut Value, path: &str) -> Result<String, String> {
    if let Some(Value::String(s)) = model::get(cache, path) {
        return Ok(s.clone());
    }
    let raw = encode(path);
    let project = Path::new(OsStr::from_bytes(&raw));
    let name = b.project_name(project).ok_or("cannot resolve project")?;
    if let Value::Object(entries) = cache {
        entries.insert(path.into(), string(&name));
    }
    Ok(name)
}
