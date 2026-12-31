use super::{field, root, rows, unique, Value, UNAVAILABLE};
use std::{
    env, fs,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
const LIMIT: u64 = 512 * 1024;
type Document<'a> = Result<(&'a Value, String, String), String>;

fn text(path: &Path) -> Option<String> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
        .ok()?;
    let info = file.metadata().ok()?;
    if !info.is_file() || info.len() > LIMIT {
        return None;
    }
    let mut s = String::new();
    file.take(LIMIT + 1).read_to_string(&mut s).ok()?;
    (s.len() <= LIMIT as usize).then_some(s)
}

fn report<'a>(docs: &'a [Value], id: &str) -> Document<'a> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    let invalid = "This report is not registered or has expired";
    if id.len() != 13
        || !id.starts_with(['r', 'm'])
        || !id[1..]
            .bytes()
            .all(|b| matches!(b, b'a'..=b'f' | b'0'..=b'9'))
    {
        return Err(invalid.into());
    }
    let doc = unique(docs.iter().filter(|d| {
        field(d, "report") == id
            && d.get("expires").and_then(Value::as_f64).unwrap_or_default() > now
    }))
    .ok_or(invalid)?;
    let state = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(".local/state")
        });
    let paths = fs::read_dir(state.join("tmux-agents"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path().join(format!("messages/{id}.txt"));
            let info = path.symlink_metadata().ok()?;
            let modified = info.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
            (info.is_file() && modified.as_secs_f64() + 604800. > now).then_some(path)
        });
    let path = unique(paths).ok_or("This report is unavailable")?;
    let title = match field(doc, "summary") {
        "" => id,
        s => s,
    };
    Ok((doc, title.into(), text(&path).ok_or(UNAVAILABLE)?))
}

// Resolve links even when a trailing component does not exist. Check containment
// before reporting any filename, then open only the resolved regular file.
fn resolve(path: &Path, depth: u8) -> Result<PathBuf, String> {
    if depth > 40 {
        return Err(UNAVAILABLE.into());
    }
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(name) => {
                let candidate = out.join(name);
                match fs::read_link(&candidate) {
                    Ok(dest) => out = resolve(&out.join(dest), depth + 1)?,
                    Err(_) => out = candidate,
                }
            }
            _ => out.push(part),
        }
    }
    Ok(out)
}

pub(super) fn read<'a>(p: &Value, m: &'a Value, id: &str, path: &str, base: &str) -> Document<'a> {
    let docs = rows(m, "docs");
    if !id.is_empty() {
        return report(docs, id);
    }
    let base = if base.is_empty() { "repo" } else { base };
    let mission = field(m, "id");
    let doc = unique(docs.iter().filter(|d| {
        root(d) == base && field(d, "path") == path && super::get(d, "path").is_some()
    }))
    .filter(|_| matches!(base, "repo" | "worktree"))
    .ok_or_else(|| format!("This document is not registered for {mission}"))?;
    let mut dir = PathBuf::from(field(p, "repo"));
    if !dir.is_absolute() {
        return Err("No repository is recorded".into());
    }
    if base == "worktree" {
        let worktree = field(m, "worktree");
        if worktree.is_empty() {
            return Err(format!("{mission} has no worktree recorded"));
        }
        dir.push(worktree);
    }
    let dir = resolve(&dir, 0)?;
    let file = match path.strip_prefix("~/") {
        Some(rest) => PathBuf::from(env::var_os("HOME").ok_or(UNAVAILABLE)?)
            .join(rest.trim_start_matches('/')),
        None => dir.join(path),
    };
    let file = resolve(&file, 0)?;
    let relative = file
        .strip_prefix(&dir)
        .map_err(|_| "This document is outside its registered root")?;
    if !file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
    {
        return Err("Not a Markdown file".into());
    }
    if !file.is_file() {
        return Err(format!(
            "File not found at {} (root: {base})",
            relative.display()
        ));
    }
    let unreadable = "This document could not be read (requires a regular UTF-8 Markdown file within the size limit)";
    let content = text(&file).ok_or(unreadable)?;
    Ok((doc, path.into(), content))
}
