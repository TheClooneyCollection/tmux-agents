//! The production [`Board`]: the registry over tmux, git, the clock and
//! the environment.
use super::{decode, env, now, Path, PathBuf, Stdio, Value};
use ta_core::board::model;
use ta_store::{
    board_git,
    paths::Paths,
    registry::{self as reg, Probe},
};
use ta_tmux::ports::Board;

pub(super) struct Live;

impl Board for Live {
    fn state_root(&self) -> PathBuf {
        Paths::from_env().state_root()
    }
    fn pane_rows(&mut self, state: &Path, format: &str) -> Result<Vec<Vec<String>>, String> {
        let mut live = crate::adapters::native::Live::escaped();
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
