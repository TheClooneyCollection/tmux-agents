mod watch;
use crate::{fallback::bin_dir, units::Outcome};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, IsTerminal, Read, Write},
    os::fd::OwnedFd,
    os::unix::process::CommandExt,
    process::{Command, ExitCode, Stdio},
};
use ta_tmux::cmd::Tmux;

const USAGE: &str = "usage: tmux-agents board [--all] [--current-all|--running|--projects] [--json] [--log N] [--watch [SECS]] [--serve [PORT]]";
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

fn parse(args: &[OsString]) -> Result<Board, &'static str> {
    let mut board = Board {
        view: "current-running",
        ..Board::default()
    };
    let mut args = args.iter().map(|s| s.to_str().unwrap_or("")).peekable();
    let mut interval = None;
    while let Some(arg) = args.next() {
        match arg {
            "-h" | "--help" => return Err(""),
            "--current-all" => board.view = "current",
            "--projects" => board.view = "projects",
            "--running" => board.view = "running",
            "--all" => board.all = true,
            "--json" => board.json = true,
            "--log" => board.log = Some(args.next().filter(|s| digits(s)).ok_or(USAGE)?.into()),
            "--serve" | "--watch" => {
                let value = args.next_if(|s| !s.starts_with("--"));
                if arg == "--serve" {
                    board.port = Some(value.or(board.port.as_deref()).unwrap_or("8765").into())
                } else {
                    interval = value.or(interval).or(Some("2"))
                }
            }
            _ => return Err(USAGE),
        }
    }
    if let Some(s) = interval {
        board.interval = s.parse().unwrap_or(u64::MAX);
        if !digits(s) || board.interval == 0 {
            eprintln!("{USAGE}");
            return Err("interval must be positive whole seconds");
        }
    }
    board.validate()?;
    Ok(board)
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

fn shell(script: &str) -> Command {
    let mut cmd = Command::new("/bin/bash");
    cmd.args(["-c", script])
        .arg(bin_dir())
        .env_remove("TMUX_AGENTS_RUST_SCRIPT");
    cmd
}

/// `agents_module --exec NAME`: the Rust unit directly when selected.
fn module(name: &str) -> Command {
    let mut cmd = crate::adapters::module::rust_module(name).unwrap_or_else(|| {
        let mut cmd = shell(r#"set -euo pipefail; . "$0/impl.sh"; agents_module --exec "$@""#);
        cmd.arg(name);
        cmd
    });
    cmd.env_remove("TMUX_AGENTS_RUST_SCRIPT");
    cmd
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
    // Stays on lib.sh: tests/board.sh injects an unresolved project through
    // a `basename` PATH stub that only the bash body reaches (M151 T97m).
    let dir = output(&mut shell(
        r#"set -euo pipefail; . "$0/lib.sh"; mission_directory"#,
    ))?;
    let limit = option("@tmux_agents_interface_limit").unwrap_or_else(|| "5".into());
    let prefix = env::var("TMUX_AGENTS_PREFIX")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| option("@tmux_agents_session_prefix"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "agents".into());
    let color =
        io::stdout().is_terminal() && env::var_os("NO_COLOR").unwrap_or_default().is_empty();
    let cache = output(
        Command::new("mktemp").arg(env::temp_dir().join("tmux-agents-board-projects.XXXXXX")),
    )?;
    Ok(Config {
        dir,
        cache,
        limit,
        prefix,
        color,
    })
}

fn execute(board: Board) -> io::Result<u8> {
    if board.interval == 0 {
        if let Some(port) = board.port {
            crate::trace::record("board-ui", true);
            return Err(module("board-serve").arg(port).exec());
        }
    }
    let config = config()?;
    if board.interval != 0 {
        return watch::run(board, &config);
    }
    let (mut reader, writer) = io::pipe()?;
    let mut snapshot = board.snapshot(&config, OwnedFd::from(writer).into())?;
    let mut child = snapshot.stdin(Stdio::null()).spawn()?;
    drop(snapshot);
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    let frame = child.wait()?;
    while bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    bytes.push(b'\n');
    if frame.success() {
        io::stdout().write_all(&bytes)?;
        Ok(0)
    } else {
        io::stderr().write_all(&bytes)?;
        Ok(1)
    }
}

pub fn run(args: &[OsString]) -> Outcome {
    Some(ExitCode::from(match parse(args) {
        Ok(board) => execute(board).unwrap_or_else(|e| {
            if e.to_string() != "command failed" {
                eprintln!("tmux-agents board: {e}")
            }
            1
        }),
        Err("") => {
            let _ = writeln!(io::stdout(), "{USAGE}\n{HELP}");
            0
        }
        Err(msg) => {
            eprintln!("{msg}");
            2
        }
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
    output(
        module("render")
            .env("BOARD_HINT", hint)
            .env("BOARD_COLUMNS", width)
            .env("BOARD_COLOR", bit(color))
            .env("LC_ALL", "C"),
    )
}
