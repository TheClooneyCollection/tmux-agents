use super::*;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use ta_store::registry::{self as reg, Error, Panes, Probe, Row};
use ta_tmux::{cmd::Tmux, snapshot as panes};

struct Live(Option<Tmux>);
impl Panes for Live {
    fn rows(&mut self, projection: &str, pane: &str) -> reg::Result<Vec<Row>> {
        let rows = panes::pane_rows(self.0.as_ref().ok_or(Error::Decline)?, projection, pane)
            .map_err(|e| Error::Tmux(e.to_string()))?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let live = reg::fields()
                    .map(|(k, _)| {
                        let raw = r.live.get(k).map(Vec::as_slice).unwrap_or_default();
                        (k.into(), Value::String(decode(raw)))
                    })
                    .collect();
                Row {
                    pane: r.id,
                    live,
                    view: decode(&r.view),
                }
            })
            .collect())
    }
    fn set(
        &mut self,
        target: &str,
        changes: &[String],
        unset: bool,
    ) -> reg::Result<Vec<(String, String)>> {
        let changes: Vec<_> = changes.iter().map(String::as_str).collect();
        let updated = panes::set_options(
            self.0.as_ref().ok_or(Error::Decline)?,
            target,
            &changes,
            unset,
        )
        .map_err(|e| Error::Tmux(e.to_string()))?;
        Ok(updated.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }
}

pub(super) fn source(state: &Path, view: &str) -> Result<Source, String> {
    let mut live = Live(Tmux::from_env().ok());
    let rows = reg::projected_rows(
        &state.join("registry"),
        "board",
        &model::projection(),
        &mut live,
        &Probe::system(),
        nonempty("TMUX").is_some(),
    )
    .map_err(|_| "cannot read pane snapshot")?;
    if rows.iter().any(|r| r.len() < 28) {
        return Err("cannot read pane snapshot".into());
    }
    let hidden = model::hidden_locations(&rows, &|args| {
        let out = Command::new("tmux")
            .args(args)
            .stderr(Stdio::inherit())
            .output()
            .ok()?;
        out.status.success().then_some(out.stdout)
    })?;
    let pane = var("TMUX_PANE");
    let width = nonempty("BOARD_COLUMNS")
        .or_else(|| {
            rows.iter()
                .find(|r| r[1] == pane)
                .and_then(|r| r.get(28).cloned())
        })
        .unwrap_or_else(|| env::var("COLUMNS").unwrap_or_else(|_| "80".into()));
    let prefix = format!(
        "{}-",
        nonempty("TMUX_AGENTS_PREFIX").unwrap_or_else(|| "agents".into())
    );
    Ok(Source {
        rows,
        hidden,
        width,
        prefix,
        running: matches!(view, "running" | "current-running"),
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
        let raw = decode(&fs::read(&path).unwrap_or_default());
        let mut fields = Vec::new();
        for (k, v) in raw.split('\n').filter_map(|l| l.split_once('=')) {
            reg::put(&mut fields, k, string(v));
        }
        sessions.insert(id, Value::Object(fields));
    }
    sessions
}

pub(super) fn project(cache: &mut Value, path: &str) -> Result<String, String> {
    if let Some(Value::String(s)) = model::get(cache, path) {
        return Ok(s.clone());
    }
    let out = Command::new("bash")
        .args([
            "-c",
            r#"set -euo pipefail; . "$1/lib.sh"; shift; mission_directory "$1""#,
            "tmux-agents-mission",
        ])
        .arg(bin_dir())
        .arg(OsStr::from_bytes(&encode(path)))
        .stderr(Stdio::inherit())
        .output()
        .map_err(err)?;
    if !out.status.success() {
        return Err("cannot resolve project".into());
    }
    let name = decode(&out.stdout)
        .trim_end_matches('\n')
        .rsplit('/')
        .next()
        .unwrap()
        .to_owned();
    if let Value::Object(entries) = cache {
        entries.push((path.into(), string(&name)))
    }
    Ok(name)
}

pub(super) struct Git;
impl model::Git for Git {
    fn repo_root(&self, path: &str) -> String {
        board_git::repo_root(path)
    }
    fn history(
        &self,
        repo: &str,
        branch: &str,
        texts: &[String],
        state: &Path,
        slot: &str,
    ) -> Value {
        board_git::history(repo, branch, texts, state, slot).to_json()
    }
    fn document(
        &self,
        path: &str,
        repo: &str,
        worktree: &str,
        existing: bool,
    ) -> Option<(String, String)> {
        board_git::document(path, repo, worktree, existing).map(|(k, v)| (k.into(), v))
    }
}
