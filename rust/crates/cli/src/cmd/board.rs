mod input;
mod output;

use crate::{fallback::bin_dir, units::Outcome};
use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
use ta_core::{
    board::{model, snapshot::*},
    json::{self, Style, Value},
    mission::record::{decode, encode},
};
use ta_store::{board_git, paths::Paths};

fn var(k: &str) -> String {
    env::var(k).unwrap_or_default()
}
fn nonempty(k: &str) -> Option<String> {
    env::var(k).ok().filter(|s| !s.is_empty())
}
fn err(e: std::io::Error) -> String {
    e.to_string()
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn name(path: &Path) -> String {
    decode(path.file_name().unwrap_or_default().as_encoded_bytes())
}

pub fn run(_: &[OsString]) -> Outcome {
    let opt = Options {
        detailed: var("BOARD_JSON") == "1",
        expanded: var("BOARD_EXPANDED"),
        log: var("BOARD_LOG").parse().unwrap_or_default(),
        all: var("BOARD_ALL") == "1",
        cursor: var("BOARD_CURSOR").parse().unwrap_or_default(),
    };
    match execute(&opt) {
        Ok(()) => Some(ExitCode::SUCCESS),
        Err(e) => {
            eprintln!("tmux-agents board: {e}");
            Some(ExitCode::FAILURE)
        }
    }
}

fn execute(opt: &Options) -> Result<(), String> {
    let dir = var("BOARD_MISSION_DIR");
    let view = env::var("BOARD_VIEW").unwrap_or_else(|_| "current".into());
    if dir.is_empty() || dir.ends_with('/') {
        return output::empty(&view, opt.detailed);
    }
    let file = nonempty("BOARD_PROJECT_CACHE");
    let mut cache = object(&[]);
    if let Some(f) = &file {
        let data = fs::read_to_string(f).map_err(err)?;
        if !data.is_empty() {
            cache = json::parse(&data).ok_or("invalid project cache")?
        }
    }
    let state = Paths::from_env().state_root();
    let src = input::source(&state, &view)?;
    let sessions = input::sessions(&state);
    let snap = Snapshot::new(src, &sessions, |p| input::project(&mut cache, p))?;
    let current = Path::new(&dir);
    let ctx = Context {
        state,
        sessions,
        snap,
        current: name(current),
    };
    let boards = ctx.boards(current, &view, opt, &mut cache)?;
    output::write(&ctx, &view, boards, opt)?;
    if let Some(f) = file {
        fs::write(f, json::dumps(&cache, Style::Default)).map_err(err)?
    }
    Ok(())
}

struct Context {
    state: PathBuf,
    sessions: Sessions,
    snap: Snapshot,
    current: String,
}
impl Context {
    fn repo(&self, project: &str) -> String {
        let cwd = env::current_dir()
            .ok()
            .filter(|_| project == self.current)
            .map(|p| p.to_string_lossy().into_owned());
        let mut seen = std::collections::HashSet::new();
        cwd.iter()
            .chain(self.snap.paths.get(project).into_iter().flatten())
            .filter(|p| seen.insert(*p))
            .map(|p| board_git::repo_root(p))
            .find(|s| !s.is_empty())
            .unwrap_or_default()
    }

    fn boards(
        &self,
        current: &Path,
        view: &str,
        opt: &Options,
        cache: &mut Value,
    ) -> Result<Vec<Value>, String> {
        let dirs = if matches!(view, "current" | "current-running") {
            vec![current.to_owned()]
        } else {
            input::files(current.parent().unwrap_or(Path::new(".")))
                .into_iter()
                .filter(|p| !name(p).starts_with('.') && p.is_dir())
                .collect()
        };
        let limit = var("BOARD_HELPER_LIMIT");
        let mut boards = Vec::new();
        for dir in &dirs {
            let project = name(dir);
            let repo = if opt.detailed {
                self.repo(&project)
            } else {
                String::new()
            };
            let (ms, repo) = model::records(
                dir,
                &repo,
                self.state.parent().unwrap(),
                opt.detailed,
                limit.as_bytes(),
                now(),
                &input::Git,
            );
            if let Some(b) = self
                .snap
                .board(&project, &repo, ms, &self.sessions, opt, |p| {
                    input::project(cache, p)
                })?
            {
                boards.push(b)
            }
        }
        if opt.detailed && matches!(view, "projects" | "running") {
            boards.extend(self.snap.extra(&dirs.iter().map(|p| name(p)).collect()));
        }
        Ok(boards)
    }
}
