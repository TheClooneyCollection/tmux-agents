mod watch;
use crate::units::Outcome;
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, IsTerminal, Write},
    process::{Command, ExitCode, Stdio},
};
use ta_tmux::cmd::Tmux;

mod options;
pub use options::command;
const HELP: &str = "Default: active work in this project. --json keeps the full project.
--current-all: Show the three most recently completed missions; --all expands earlier done missions.
Watch keys: p active here, c full project, r active across projects, A projects (current view key returns to previous view; no previous view leaves it unchanged); j/k or arrows select; Enter/Space history; a toggles all missions; d toggles done agents; q or Ctrl-C quits.";

#[derive(Default)]
struct Board {
    view: &'static str,
    previous: &'static str,
    all: bool,
    done: bool,
    cursor: usize,
    expanded: String,
    log: Option<String>,
    json: bool,
    interval: u64,
    port: Option<String>,
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

impl Board {
    fn validate(&mut self) -> Result<(), &'static str> {
        if let Some(port) = &self.port {
            if !digits(port) {
                return Err("port must be between 0 and 65535");
            }
            if self.json || self.log.is_some() {
                return Err("--serve cannot combine with --json or --log");
            }
            if self.interval == 0 && (self.view != "current-running" || self.all) {
                return Err(
                    "--serve requires --watch with --current-all, --running, --projects or --all",
                );
            }
        }
        if self.interval != 0 && self.json {
            return Err("--json cannot combine with --watch");
        }
        if self.view == "current-running" && (self.json || self.all) {
            self.view = "current"
        }
        if self.interval != 0 && !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
            return Err("tmux-agents board: --watch requires a terminal");
        }
        Ok(())
    }

    /// The one-shot snapshot this board asks for, run in process.
    fn request(&self, config: &Config) -> crate::cmd::board::Request {
        use ta_core::board::snapshot::Options;
        let mut render = crate::cmd::render::board::options();
        render.color = config.color;
        render.spin = false;
        render.show_done = self.done;
        render.all = self.all;
        render.picker = false;
        render.view = self.view.as_bytes().to_vec();
        crate::cmd::board::Request {
            opt: Options {
                detailed: self.json,
                expanded: self.expanded.clone(),
                log: self
                    .log
                    .as_deref()
                    .unwrap_or("0")
                    .parse()
                    .unwrap_or_default(),
                all: self.all,
                cursor: self.cursor,
            },
            render,
            view: self.view.into(),
            dir: config.dir.clone(),
            limit: config.limit.clone(),
            cache: Some(config.cache.clone()),
            selection: Some(format!("{}.selection", config.cache)),
            prefix: config.prefix.clone(),
            columns: env::var("BOARD_COLUMNS").ok().filter(|c| !c.is_empty()),
        }
    }

    /// The board module with both streams on `out`, as bash's `2>&1`
    /// captured them, successful diagnostics included.
    fn snapshot(&self, config: &Config, out: fs::File) -> io::Result<Command> {
        let mut cmd = module("board");
        cmd.stderr(out.try_clone()?).stdout(out);
        cmd.env("BOARD_VIEW", self.view)
            .env("BOARD_ALL", bit(self.all))
            .env("BOARD_JSON", bit(self.json))
            .env("BOARD_SHOW_DONE", bit(self.done))
            .env("BOARD_LOG", self.log.as_deref().unwrap_or("0"))
            .env("BOARD_CURSOR", self.cursor.to_string())
            .env("BOARD_EXPANDED", &self.expanded)
            .env("BOARD_PICKER", bit(self.interval != 0))
            .env("BOARD_MISSION_DIR", &config.dir)
            .env("BOARD_HELPER_LIMIT", &config.limit)
            .env("BOARD_PROJECT_CACHE", &config.cache)
            .env(
                "BOARD_SELECTION_FILE",
                format!("{}.selection", config.cache),
            )
            .env("TMUX_AGENTS_PREFIX", &config.prefix)
            .env("BOARD_COLOR", bit(config.color))
            .env("BOARD_SPIN", bit(config.color && self.interval != 0));
        Ok(cmd)
    }
}

fn bit(b: bool) -> &'static str {
    if b {
        "1"
    } else {
        "0"
    }
}

/// `agents_module --exec NAME`: the Rust unit.
fn module(name: &str) -> Command {
    crate::adapters::module::agents_module(name)
}

struct Config {
    dir: String,
    cache: String,
    limit: String,
    prefix: String,
    color: bool,
}

impl Drop for Config {
    fn drop(&mut self) {
        for suffix in ["", ".selection", ".selection-next", ".frame", ".error"] {
            let _ = fs::remove_file(format!("{}{suffix}", self.cache));
        }
    }
}

fn output(cmd: &mut Command) -> io::Result<String> {
    let out = cmd.stderr(Stdio::inherit()).output()?;
    if !out.status.success() {
        return Err(io::Error::other("command failed"));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .trim_end_matches('\n')
        .to_owned())
}

fn config() -> io::Result<Config> {
    let tmux = Tmux::from_env().ok();
    let option = |key: &str| {
        tmux.as_ref()?
            .checked(&["show-option", "-gqv", key])
            .ok()
            .map(|v| {
                String::from_utf8_lossy(&v)
                    .trim_end_matches('\n')
                    .to_owned()
            })
    };
    let dir = crate::cmd::mission::mission_directory(None)?
        .to_string_lossy()
        .into_owned();
    let limit = option("@tmux_agents_interface_limit").unwrap_or_else(|| "5".into());
    let prefix = env::var("TMUX_AGENTS_PREFIX")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| option("@tmux_agents_session_prefix"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "agents".into());
    let color =
        io::stdout().is_terminal() && env::var_os("NO_COLOR").unwrap_or_default().is_empty();
    let (_, cache) = tempfile::Builder::new()
        .prefix("tmux-agents-board-projects.")
        .tempfile_in(env::temp_dir())?
        .keep()
        .map_err(|e| e.error)?;
    let cache = cache.to_string_lossy().into_owned();
    Ok(Config {
        dir,
        cache,
        limit,
        prefix,
        color,
    })
}

fn execute(board: Board) -> io::Result<u8> {
    let config = config()?;
    if board.interval != 0 {
        return watch::run(board, &config);
    }
    let mut bytes = Vec::new();
    let frame = crate::cmd::board::write(&board.request(&config), &mut bytes);
    if let Err(e) = &frame {
        bytes.extend_from_slice(format!("tmux-agents board: {e}\n").as_bytes());
    }
    while bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    bytes.push(b'\n');
    if frame.is_ok() {
        io::stdout().write_all(&bytes)?;
        Ok(0)
    } else {
        io::stderr().write_all(&bytes)?;
        Ok(1)
    }
}

pub fn run(args: &[OsString]) -> Outcome {
    Some(ExitCode::from(match options::parse(args) {
        // `--serve` without `--watch` is the board server itself.
        Ok(Board {
            interval: 0,
            port: Some(port),
            ..
        }) => return crate::cmd::board_serve::run(&[port.into()]),
        Ok(board) => execute(board).unwrap_or_else(|e| {
            if e.to_string() != "command failed" {
                eprintln!("tmux-agents board: {e}")
            }
            1
        }),
        Err(code) => code,
    }))
}
fn fps() -> u64 {
    if Tmux::from_env().is_err() {
        return 10;
    }
    let raw = ta_tmux::options::settings(None).option("@tmux_agents_chip_fps", "10");
    let s = raw.to_string_lossy();
    if !digits(&s) {
        return 10;
    }
    s.parse::<u64>().unwrap_or(30).clamp(1, 30)
}

impl Board {
    fn select(&mut self, c: &Config, key: [u8; 3]) -> bool {
        let selection = fs::read_to_string(format!("{}.selection", c.cache)).unwrap_or_default();
        let mut fields = selection.split_whitespace();
        let id = format!("|{}|", fields.next().unwrap_or_default());
        let n = fields
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        if n == 0 {
            return false;
        }
        if self.cursor >= n {
            self.cursor = 0
        }
        match key {
            [b'j', ..] | [27, b'[', b'B'] => self.cursor = (self.cursor + 1) % n,
            [b'k', ..] | [27, b'[', b'A'] => self.cursor = (self.cursor + n - 1) % n,
            _ if self.expanded.contains(&id) => self.expanded = self.expanded.replace(&id, ""),
            _ => self.expanded.push_str(&id),
        }
        true
    }
}
fn footer(hint: &str, columns: &str, color: bool) -> io::Result<String> {
    let width = if columns.is_empty() {
        "1000000"
    } else {
        columns
    };
    let mut opts = crate::cmd::render::board::options();
    opts.color = color;
    let out = ta_core::board::render::hint(hint.as_bytes(), width.as_bytes(), &opts);
    Ok(String::from_utf8_lossy(&out)
        .trim_end_matches('\n')
        .to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(color: bool) -> Config {
        Config {
            dir: "/missions/p".into(),
            cache: "/nonexistent/board-cache".into(),
            limit: "5".into(),
            prefix: "helpers".into(),
            color,
        }
    }

    fn board() -> Board {
        Board {
            view: "running",
            all: true,
            done: true,
            log: Some("3".into()),
            json: true,
            cursor: 2,
            expanded: "|M1|".into(),
            ..Board::default()
        }
    }

    #[test]
    fn one_shot_boards_never_spin_or_pick() {
        for color in [false, true] {
            let req = board().request(&config(color));
            assert_eq!(req.render.color, color);
            assert!(!req.render.spin && !req.render.picker);
            assert!(req.render.show_done && req.render.all);
            assert_eq!(req.render.view, b"running");
        }
    }

    #[test]
    fn one_shot_requests_carry_the_board_and_its_config() {
        let req = board().request(&config(false));
        assert_eq!(
            (req.view.as_str(), req.dir.as_str()),
            ("running", "/missions/p")
        );
        assert_eq!((req.limit.as_str(), req.prefix.as_str()), ("5", "helpers"));
        assert_eq!(req.cache.as_deref(), Some("/nonexistent/board-cache"));
        let selection = req.selection.as_deref();
        assert_eq!(selection, Some("/nonexistent/board-cache.selection"));
        let opt = &req.opt;
        assert!(opt.detailed && opt.all);
        assert_eq!((opt.log, opt.cursor, opt.expanded.as_str()), (3, 2, "|M1|"));
    }
}
