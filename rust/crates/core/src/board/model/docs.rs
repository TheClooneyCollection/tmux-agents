//! Commits and documents of a detailed mission record.
use super::value::{field, get, items, obj, s, text};
use super::{Git, Record};
use crate::json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;

fn quote(b: u8) -> bool {
    matches!(b, b'"' | b'\'' | b'`')
}

/// `[^\s"'`<>()\[\]]` with ASCII `\s`.
fn plain(b: u8) -> bool {
    !(quote(b) || b" \t\n\r\x0b\x0c<>()[]".contains(&b))
}

/// Markdown paths a log text names, quoted or bare (the Python `findall`).
fn log_docs(text: &str) -> Vec<&str> {
    let b = text.as_bytes();
    let md = |end: usize, start: usize| end >= start + 4 && &b[end - 3..end] == b".md";
    let word = |e: usize| e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'_');
    let mut found = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if quote(b[i]) {
            let mut j = i + 1;
            while j < b.len() && !quote(b[j]) && b[j] != b'\n' {
                j += 1;
            }
            if j < b.len() && quote(b[j]) && md(j, i + 1) {
                found.push(&text[i + 1..j]);
                i = j + 1;
            } else {
                i += 1;
            }
        } else if plain(b[i]) {
            let mut k = i;
            while k < b.len() && plain(b[k]) {
                k += 1;
            }
            match (i + 4..=k).rev().find(|&e| md(e, i) && !word(e)) {
                Some(e) => {
                    found.push(&text[i..e]);
                    i = e;
                }
                // A later start in the same run has a subset of these ends.
                None => i = k,
            }
        } else {
            i += 1;
        }
    }
    found
}

/// `os.path.join` of two parts.
fn join(base: &str, path: &str) -> String {
    if path.starts_with('/') || base.is_empty() {
        path.to_owned()
    } else if base.ends_with('/') {
        format!("{base}{path}")
    } else {
        format!("{base}/{path}")
    }
}

fn cwd() -> String {
    std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `doc-root=ROOT:PATH` lines of a mission file, by path.
fn doc_roots(raw: &[String]) -> HashMap<String, String> {
    let mut roots = HashMap::new();
    for line in raw {
        if let Some((root @ ("repo" | "worktree"), path)) = line
            .strip_prefix("doc-root=")
            .and_then(|r| r.split_once(':'))
        {
            roots.insert(path.to_owned(), root.to_owned());
        }
    }
    roots
}

/// Candidate (path, source) pairs: set, then history, then log texts.
fn doc_candidates(raw: &[String], history: &Value, texts: &[String]) -> Vec<(String, String)> {
    let mut list: Vec<(String, String)> = raw
        .iter()
        .filter_map(|line| Some((line.strip_prefix("doc=")?.to_owned(), "set".to_owned())))
        .collect();
    for doc in items(get(history, "docs")) {
        list.push((
            text(get(doc, "path")).to_owned(),
            text(get(doc, "source")).to_owned(),
        ));
    }
    for t in texts {
        list.extend(
            log_docs(t)
                .into_iter()
                .map(|p| (p.to_owned(), "log".to_owned())),
        );
    }
    list
}

/// Commits and documents for one mission.
pub(super) fn enrich(
    m: &Record,
    raw: &[String],
    repo: &mut String,
    slot: &str,
    state: &Path,
    git: &dyn Git,
    texts: &[String],
) -> (Value, Vec<Value>) {
    let mut worktree = text(field(m, "worktree")).to_owned();
    if !worktree.is_empty() {
        let base = if repo.is_empty() { cwd() } else { repo.clone() };
        worktree = join(&base, &worktree);
        if repo.is_empty() {
            *repo = git.repo_root(&worktree);
        }
    }
    let target = if worktree.is_empty() {
        repo.as_str()
    } else {
        &worktree
    };
    let history = git.history(target, text(field(m, "branch")), texts, state, slot);
    let roots = doc_roots(raw);
    let (mut seen, mut docs) = (HashSet::new(), Vec::new());
    for (path, source) in doc_candidates(raw, &history, texts) {
        let pair = match roots.get(&path) {
            Some(root) if source == "set" => Some((root.clone(), path)),
            _ => git.document(&path, repo, &worktree, source == "log"),
        };
        if let Some((root, path)) = pair {
            if seen.insert((root.clone(), path.clone())) {
                docs.push(obj(&[
                    ("root", s(&root)),
                    ("path", s(&path)),
                    ("source", s(&source)),
                ]));
            }
        }
    }
    let commits = get(&history, "commits").cloned();
    (commits.unwrap_or(Value::Array(Vec::new())), docs)
}
