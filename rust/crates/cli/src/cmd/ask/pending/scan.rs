//! The queue scans of `--pending` and `--retry`, as their `find`, glob and
//! `sort` pipelines list bodies. Paths sort by bytes.

use std::fs;
use std::path::Path;

const BODIES: [&str; 3] = [".msg", ".sending", ".undelivered"];

/// The non-hidden entries of `dir`, as a glob `*` lists them.
fn names(dir: &str) -> Vec<String> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let names = entries.filter_map(|e| e.file_name().into_string().ok());
    names.filter(|n| !n.starts_with('.')).collect()
}

/// `BASE/*/LITERAL` for each existing path, unsorted.
fn glob(base: &str, literal: &str) -> Vec<String> {
    let paths = names(base)
        .into_iter()
        .map(|n| format!("{base}/{n}/{literal}"));
    paths.filter(|p| fs::symlink_metadata(p).is_ok()).collect()
}

/// `${path%/*/*}`: the path without its last two components.
fn strip_two(path: &str) -> &str {
    let Some(last) = path.rfind('/') else {
        return path;
    };
    match path[..last].rfind('/') {
        Some(cut) => &path[..cut],
        None => path,
    }
}

/// `dirname PATH`.
fn dirname(path: &str) -> String {
    match Path::new(path).parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_string_lossy().into_owned(),
        _ => ".".into(),
    }
}

/// Regular files under `dir` (symlinks not followed) whose names end in
/// one of `suffixes`; `depth` limits the levels below `dir`.
fn find(dir: &str, suffixes: &[&str], depth: Option<u32>, out: &mut Vec<String>) {
    let Ok(meta) = fs::symlink_metadata(dir) else {
        return;
    };
    if !meta.is_dir() || depth == Some(0) {
        return;
    }
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let path = format!("{dir}/{name}");
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_file() && suffixes.iter().any(|s| name.ends_with(s)) {
            out.push(path);
        } else if kind.is_dir() {
            find(&path, suffixes, depth.map(|d| d - 1), out);
        }
    }
}

/// `find "$(dirname QUEUE)" ROOT/../*/mailbox/*/new -type f` for bodies,
/// then `sort`.
pub(super) fn all(queue: &str, root: &str) -> Vec<String> {
    let mut starts = vec![dirname(queue)];
    for mailbox in glob(strip_two(root), "mailbox") {
        starts.extend(glob(&mailbox, "new"));
    }
    let mut out = Vec::new();
    for start in starts {
        find(&start, &BODIES, None, &mut out);
    }
    out.sort();
    out
}

/// `ROOT/*/new/*SUFFIX`, sorted as a glob expands.
fn bodies(root: &str, suffix: &str) -> Vec<String> {
    let mut out = Vec::new();
    for new in glob(root, "new") {
        let found = names(&new).into_iter().filter(|n| n.ends_with(suffix));
        out.extend(found.map(|n| format!("{new}/{n}")));
    }
    out.sort();
    out
}

/// `ROOT/*/new/*.msg ROOT/*/new/*.sending`.
pub(super) fn queued(root: &str) -> Vec<String> {
    let mut out = bodies(root, ".msg");
    out.extend(bodies(root, ".sending"));
    out
}

/// Saved `.undelivered` bodies beside and in the queue and in each
/// mailbox, ordered by file name, then path.
pub(super) fn saved(queue: &str, root: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut starts = vec![dirname(queue), queue.to_owned()];
    starts.extend(glob(root, "new"));
    for start in starts {
        find(&start, &[".undelivered"], Some(1), &mut out);
    }
    let key = |p: &String| format!("{}\t{p}", p.rsplit('/').next().unwrap_or_default());
    out.sort_by_cached_key(key);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_two_drops_the_socket_and_mailbox() {
        assert_eq!(
            strip_two("/s/tmux-agents/default/mailbox"),
            "/s/tmux-agents"
        );
        assert_eq!(strip_two("a/b"), "a/b");
        assert_eq!(strip_two("x"), "x");
    }

    #[test]
    fn scans_order_bodies_like_the_shell() {
        let base = std::env::temp_dir().join(format!("ta-scan-{}", std::process::id()));
        let root = base.join("state/tmux-agents/default/mailbox");
        let queue = base.join("queue/default");
        for dir in [root.join("a1/new/deep"), root.join("b2/new"), queue.clone()] {
            fs::create_dir_all(dir).unwrap();
        }
        for file in [
            "a1/new/2-x.msg",
            "a1/new/deep/1-y.sending",
            "b2/new/1-z.msg",
            "b2/new/3-q.undelivered",
            "b2/new/.h.msg",
        ] {
            fs::write(root.join(file), "x").unwrap();
        }
        fs::write(queue.join("2-w.undelivered"), "x").unwrap();
        let (q, r) = (queue.to_str().unwrap(), root.to_str().unwrap());
        let tail = |v: Vec<String>| -> Vec<String> {
            let n = base.to_str().unwrap().len();
            v.into_iter().map(|p| p[n..].to_owned()).collect()
        };
        let m = "/state/tmux-agents/default/mailbox";
        assert_eq!(
            tail(queued(r)),
            [format!("{m}/a1/new/2-x.msg"), format!("{m}/b2/new/1-z.msg")]
        );
        assert_eq!(
            tail(saved(q, r)),
            [
                "/queue/default/2-w.undelivered".to_owned(),
                format!("{m}/b2/new/3-q.undelivered")
            ]
        );
        assert_eq!(tail(all(q, r)).len(), 6);
        fs::remove_dir_all(&base).unwrap();
    }
}
