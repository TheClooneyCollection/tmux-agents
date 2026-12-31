//! The production [`Board`]: the registry over tmux, git, the clock and
//! the environment.
use super::{decode, env, now, Path, PathBuf, Stdio, Value};
use ta_core::board::model;
use ta_store::{
    board_git,
    paths::Paths,
    registry::{self as reg, Error, Panes, Probe, Row},
};
use ta_tmux::{cmd::Tmux, ports::Board, snapshot as panes};

pub(super) struct Live;

impl Board for Live {
    fn state_root(&self) -> PathBuf {
        Paths::from_env().state_root()
    }
    fn pane_rows(&mut self, state: &Path, format: &str) -> Result<Vec<Vec<String>>, String> {
        let mut live = Registry(Tmux::from_env_or_plain());
        let in_tmux = env::var_os("TMUX").is_some_and(|v| !v.is_empty());
        let registry = state.join("registry");
        reg::projected_rows(
            &registry,
            "board",
            format,
            &mut live,
            &Probe::system(),
            in_tmux,
        )
        .map_err(|_| "cannot read pane snapshot".to_owned())
    }
    fn probe(&self, args: &[String]) -> Option<Vec<u8>> {
        let out = ta_tmux::cmd::command()
            .args(args)
            .stderr(Stdio::inherit())
            .output()
            .ok()?;
        out.status.success().then_some(out.stdout)
    }
    fn var(&self, key: &str) -> Option<String> {
        env::var(key).ok()
    }
    fn project_name(&self, path: &Path) -> Option<String> {
        let directory = crate::cmd::mission::mission_directory(Some(path)).ok()?;
        Some(decode(
            directory.file_name().unwrap_or_default().as_encoded_bytes(),
        ))
    }
    fn cwd(&self) -> std::io::Result<PathBuf> {
        env::current_dir()
    }
    fn now(&self) -> u64 {
        now()
    }
    fn git(&self) -> &dyn model::Git {
        &Git
    }
}

struct Registry(Tmux);
impl Panes for Registry {
    fn rows(&mut self, projection: &str, pane: &str) -> reg::Result<Vec<Row>> {
        let rows =
            panes::pane_rows(&self.0, projection, pane).map_err(|e| Error::Tmux(e.to_string()))?;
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
        let updated = panes::set_options(&self.0, target, &changes, unset)
            .map_err(|e| Error::Tmux(e.to_string()))?;
        Ok(updated.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }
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
