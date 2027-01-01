mod input;
mod live;
mod output;
#[cfg(test)]
mod tests;

use crate::units::Outcome;
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{ExitCode, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
use ta_core::{
    board::{model, snapshot::*},
    json::{self, Value},
    mission::record::{decode, encode},
};
use ta_tmux::ports::Board;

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

/// One board snapshot, typed: what `tmux-agents board` used to pass its
/// board unit through `BOARD_*` variables.
pub struct Request {
    pub opt: Options,
    pub render: ta_core::board::render::Options,
    pub view: String,
    pub dir: String,
    pub limit: String,
    pub cache: Option<String>,
    pub selection: Option<String>,
    pub prefix: String,
    pub columns: Option<String>,
}

impl Request {
    /// The request the board unit reads from its environment.
    fn from_env() -> Self {
        Request {
            opt: Options {
                detailed: var("BOARD_JSON") == "1",
                expanded: var("BOARD_EXPANDED"),
                log: var("BOARD_LOG").parse().unwrap_or_default(),
                all: var("BOARD_ALL") == "1",
                cursor: var("BOARD_CURSOR").parse().unwrap_or_default(),
            },
            render: crate::cmd::render::board::options(),
            view: env::var("BOARD_VIEW").unwrap_or_else(|_| "current".into()),
            dir: var("BOARD_MISSION_DIR"),
            limit: var("BOARD_HELPER_LIMIT"),
            cache: nonempty("BOARD_PROJECT_CACHE"),
            selection: nonempty("BOARD_SELECTION_FILE"),
            prefix: nonempty("TMUX_AGENTS_PREFIX").unwrap_or_else(|| "agents".into()),
            columns: nonempty("BOARD_COLUMNS"),
        }
    }
}

/// The board unit: the snapshot its environment asks for, on stdout. The
/// watch loop and the board server run it as a child they can stop.
pub fn run(_: &[OsString]) -> Outcome {
    match write(&Request::from_env(), &mut io::stdout().lock()) {
        Ok(()) => Some(ExitCode::SUCCESS),
        Err(e) => {
            eprintln!("tmux-agents board: {e}");
            Some(ExitCode::FAILURE)
        }
    }
}

/// One board snapshot onto `out`, in process.
pub fn write(req: &Request, out: &mut dyn Write) -> Result<(), String> {
    snapshot(&mut live::Live, req, out)
}

/// One board snapshot over B onto `out`.
fn snapshot(b: &mut dyn Board, req: &Request, out: &mut dyn Write) -> Result<(), String> {
    let (dir, view, opt) = (&req.dir, &req.view, &req.opt);
    if dir.is_empty() || dir.ends_with('/') {
        return output::empty(out, view, opt.detailed, b.cwd());
    }
    let file = req.cache.as_ref();
    let mut cache = object(&[]);
    if let Some(f) = &file {
        let data = fs::read_to_string(f).map_err(err)?;
        if !data.is_empty() {
            cache = json::parse(&data).ok_or("invalid project cache")?
        }
    }
    let state = b.state_root();
    let src = input::source(b, &state, req)?;
    let sessions = input::sessions(&state);
    let snap = Snapshot::new(src, &sessions, |p| input::project(b, &mut cache, p))?;
    let current = Path::new(dir);
    let ctx = Context {
        state,
        sessions,
        snap,
        current: name(current),
        now: b.now(),
    };
    let boards = ctx.boards(b, current, req, &mut cache)?;
    output::write(out, &ctx, req, boards)?;
    if let Some(f) = file {
        fs::write(f, json::dumps(&cache)).map_err(err)?
    }
    Ok(())
}

struct Context {
    state: PathBuf,
    sessions: Sessions,
    snap: Snapshot,
    current: String,
    now: u64,
}
impl Context {
    fn repo(&self, b: &dyn Board, project: &str) -> String {
        let cwd = b
            .cwd()
            .ok()
            .filter(|_| project == self.current)
            .map(|p| p.to_string_lossy().into_owned());
        let mut seen = std::collections::HashSet::new();
        cwd.iter()
            .chain(self.snap.paths.get(project).into_iter().flatten())
            .filter(|p| seen.insert(*p))
            .map(|p| b.git().repo_root(p))
            .find(|s| !s.is_empty())
            .unwrap_or_default()
    }

    fn boards(
        &self,
        b: &dyn Board,
        current: &Path,
        req: &Request,
        cache: &mut Value,
    ) -> Result<(Vec<Value>, Vec<ta_core::board::render::Board>), String> {
        let (view, opt) = (req.view.as_str(), &req.opt);
        let dirs = if matches!(view, "current" | "current-running") {
            vec![current.to_owned()]
        } else {
            input::files(current.parent().unwrap_or(Path::new(".")))
                .into_iter()
                .filter(|p| !name(p).starts_with('.') && p.is_dir())
                .collect()
        };
        let limit = &req.limit;
        let (mut boards, mut frames) = (Vec::new(), Vec::new());
        for dir in &dirs {
            let project = name(dir);
            let repo = if opt.detailed {
                self.repo(b, &project)
            } else {
                String::new()
            };
            let (ms, repo) = model::records(
                dir,
                &repo,
                self.state.parent().unwrap(),
                opt.detailed,
                limit.as_bytes(),
                b.now(),
                b.git(),
            );
            if let Some((b, frame)) =
                self.snap
                    .board(&project, &repo, ms, &self.sessions, opt, |p| {
                        input::project(b, cache, p)
                    })?
            {
                boards.push(b);
                frames.extend(frame);
            }
        }
        if opt.detailed && matches!(view, "projects" | "running") {
            boards.extend(self.snap.extra(&dirs.iter().map(|p| name(p)).collect()));
        }
        Ok((boards, frames))
    }
}
