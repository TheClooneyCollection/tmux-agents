//! `tmux-agents main-sequence`: open the configured project windows in line
//! order on one owner session, then join a separate `main-N` client.
mod hooks;
mod launch;
mod open;

use crate::{fallback, units::Outcome};
use std::{
    env,
    ffi::{OsStr, OsString},
    io::Write,
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        process::{CommandExt, ExitStatusExt},
    },
    path::{Component, Path, PathBuf},
    process::{Command, ExitCode, ExitStatus, Stdio},
};
use ta_core::{projects, settings::Settings};
use ta_store::paths::Paths;
use ta_tmux::options;

const HELP: &str = "usage: tmux-agents main-sequence [--add-missing] [--no-attach]
       tmux-agents main-sequence diff [--json]
       tmux-agents main-sequence list
       tmux-agents main-sequence add DIR [name=NAME] [role=main] [shell] [command=CMD] [resume=ID] [--at N]
       tmux-agents main-sequence set DIR|NAME resume=ID|command=CMD
       tmux-agents main-sequence unset DIR|NAME resume|command

Open configured projects in line order, then join a separate main-N client.
--add-missing adds missing window names to an existing group.
--no-attach creates no client session and does not attach.
Settings: TMUX_MAIN_SEQUENCE_SESSION / _CONFIG / _AGENT / _SOCKET.
Config: ${XDG_CONFIG_HOME:-$HOME/.config}/tmux-agents/projects;
fallback: ~/.config/tmux-main-sequence/projects. No built-in projects.
--at N inserts before project N (1-based); omitted means append.
Lines: DIR [name=NAME] [role=main] [shell] [command=CMD] [resume=ID]. Quote paths/values with spaces.
diff compares config with the live main group, read-only (no attach or autosave).
Exit: 0 match, 1 differences, 2 error; --json emits structured rows.
Resume fix: tmux-agents main-sequence set NAME resume=ID
Main windows autosave order, names, directories and current session IDs.
Main layout: left main, top-right board, bottom-right shell.
command= runs in the default shell, then leaves an interactive shell.
shell and command= open plain windows and ignore resume= with a warning.
";

/// `Err` is the exit status `set -e` would leave with.
pub(super) type Run<T = ()> = Result<T, u8>;
type Loaded = Settings<Box<dyn FnMut() -> Vec<u8>>>;

pub(super) fn code(status: ExitStatus) -> u8 {
    match (status.code(), status.signal()) {
        (Some(c), _) => c as u8,
        (None, Some(s)) => 128 + s as u8,
        _ => 1,
    }
}

fn spawned(e: std::io::Error) -> u8 {
    if e.kind() == std::io::ErrorKind::NotFound {
        127
    } else {
        126
    }
}

/// Untrimmed stdout of a checked command, stderr passed through.
fn output(cmd: &mut Command) -> Run<Vec<u8>> {
    let out = cmd.stderr(Stdio::inherit()).output().map_err(spawned)?;
    match out.status.success() {
        true => Ok(out.stdout),
        false => Err(code(out.status)),
    }
}

/// `x="$(cmd)"` under `set -e`: trimmed stdout, or the command's status.
pub(super) fn capture(cmd: &mut Command) -> Run<Vec<u8>> {
    output(cmd).map(|out| projects::trim(&out).to_vec())
}

/// A plain command under `set -e`.
pub(super) fn status(cmd: &mut Command) -> Run {
    match code(cmd.status().map_err(spawned)?) {
        0 => Ok(()),
        c => Err(c),
    }
}

/// Output whose status nobody checks (`< <(...)`, `$(...)` inside `[ ]`).
pub(super) fn loose(cmd: &mut Command, stderr: bool) -> Vec<u8> {
    let err = if stderr {
        Stdio::inherit()
    } else {
        Stdio::null()
    };
    cmd.stderr(err)
        .output()
        .map(|o| o.stdout)
        .unwrap_or_default()
}

pub(super) fn os(bytes: &[u8]) -> &OsStr {
    OsStr::from_bytes(bytes)
}

/// `basename "$0"` and `$here`, absolute and logical as `cd && pwd` makes it.
fn names() -> (Vec<u8>, PathBuf) {
    let script =
        env::var_os("TMUX_AGENTS_RUST_SCRIPT").unwrap_or("tmux-agents-main-sequence".into());
    let prog = Path::new(&script)
        .file_name()
        .unwrap_or_default()
        .as_bytes()
        .to_vec();
    let real = env::current_dir().ok().and_then(|d| d.canonicalize().ok());
    let pwd = env::var_os("PWD").map(PathBuf::from);
    let pwd = pwd.filter(|p| p.is_absolute() && p.canonicalize().ok() == real);
    let base = pwd.or_else(|| env::current_dir().ok()).unwrap_or_default();
    let mut here = PathBuf::from("/");
    for part in base.join(fallback::bin_dir()).components() {
        match part {
            Component::ParentDir => drop(here.pop()),
            Component::Normal(p) => here.push(p),
            _ => {}
        }
    }
    (prog, here)
}

pub(super) fn var(name: &str) -> OsString {
    env::var_os(name).unwrap_or_default()
}

/// `${NAME:-default}`.
pub(super) fn or(name: &str, default: impl Into<OsString>) -> OsString {
    Some(var(name))
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.into())
}

fn tmux_on(sock: Option<&OsStr>) -> Command {
    let mut cmd = Command::new("tmux");
    if let Some(sock) = sock {
        cmd.arg("-L").arg(sock);
    }
    cmd
}

fn loader(sock: Option<OsString>) -> Loaded {
    Settings::new(Box::new(move || {
        let mut cmd = tmux_on(sock.as_deref());
        loose(cmd.args(["show-options", "-g"]).stdin(Stdio::null()), false)
    }))
}

/// The launcher state `projects_settings` leaves behind.
pub(super) struct Ctx {
    prog: Vec<u8>,
    here: PathBuf,
    sock: Option<OsString>,
    settings: Loaded,
    session: Vec<u8>,
    read: OsString,
    write: OsString,
    agent: OsString,
}

impl Ctx {
    fn tmux(&self) -> Command {
        tmux_on(self.sock.as_deref())
    }
    fn die(&self, msg: &[u8]) -> u8 {
        warn(&[&self.prog, b": ", msg, b"\n"]);
        1
    }
    fn get(&mut self, env: &str, key: &str, default: &str) -> OsString {
        options::get(&mut self.settings, env, key, default)
    }
    fn script(&self, name: &str) -> Command {
        ta_core::exe::command(&self.here, name)
    }
    fn set(&self, flags: &[&str], target: &[u8], key: &str, value: impl AsRef<OsStr>) -> Run {
        let mut cmd = self.tmux();
        cmd.arg("set-option").args(flags).arg("-t").arg(os(target));
        status(cmd.arg(key).arg(value))
    }
    fn display(&self, target: Option<&OsStr>, format: &str) -> Command {
        let mut cmd = self.tmux();
        cmd.args(["display", "-p"]);
        if let Some(t) = target {
            cmd.arg("-t").arg(t);
        }
        cmd.arg(format);
        cmd
    }

    /// Resolve settings on the requested socket, never the caller's server.
    fn pin(&mut self, sock: OsString) -> Run {
        let has = self
            .tmux()
            .arg("has-session")
            .stderr(Stdio::null())
            .status();
        if has.is_ok_and(|s| s.success()) {
            let socket = capture(&mut self.display(None, "#{socket_path}"))?;
            if socket.is_empty() || socket.ends_with(b"/default") {
                return Err(self.die(b"unsafe named project socket"));
            }
            env::set_var("TMUX", os(&socket));
        }
        self.settings = loader(Some(sock));
        Ok(())
    }

    /// `projects_settings`.
    fn load() -> Run<Ctx> {
        let (prog, here) = names();
        let mut settings = loader(None);
        let keys = (
            "TMUX_MAIN_SEQUENCE_SOCKET",
            "@tmux_agents_main_sequence_socket",
        );
        let sock = Some(options::get(&mut settings, keys.0, keys.1, "")).filter(|s| !s.is_empty());
        let (read, write, agent) = (OsString::new(), OsString::new(), OsString::new());
        let mut c = Ctx {
            prog,
            here,
            sock,
            settings,
            session: vec![],
            read,
            write,
            agent,
        };
        if let Some(sock) = c.sock.clone() {
            c.pin(sock)?;
        }
        let session = c.get(
            "TMUX_MAIN_SEQUENCE_SESSION",
            "@tmux_agents_main_sequence_session",
            "main",
        );
        c.session = session.into_vec();
        let config = c.get(
            "TMUX_MAIN_SEQUENCE_CONFIG",
            "@tmux_agents_projects_config",
            "",
        );
        c.agent = c.get(
            "TMUX_MAIN_SEQUENCE_AGENT",
            "@tmux_agents_main_sequence_agent",
            "",
        );
        let home = PathBuf::from(var("HOME"));
        let root = PathBuf::from(or("XDG_CONFIG_HOME", home.join(".config")));
        c.write = match config.is_empty() {
            true => root.join("tmux-agents/projects").into(),
            false => config.clone(),
        };
        c.read = c.write.clone();
        let legacy = home.join(".config/tmux-main-sequence/projects");
        if config.is_empty() && !Path::new(&c.read).exists() && legacy.is_file() {
            c.read = legacy.into();
        }
        Ok(c)
    }

    fn config(&self, action: &str) -> Command {
        let mut cmd = self.script("tmux-agents-project-config");
        cmd.arg(action).arg(&self.read).arg(&self.write);
        cmd
    }

    fn diff(&self, args: &[OsString]) -> Run {
        if args.len() > 1 || args.first().is_some_and(|a| a != "--json") {
            eprint!("{HELP}");
            return Err(2);
        }
        let socket = capture(&mut self.display(None, "#{socket_path}")).map_err(|_| 2)?;
        if socket.is_empty() {
            return Err(2);
        }
        env::set_var("TMUX", os(&socket));
        let mut cmd = self.config("diff");
        cmd.arg(os(&self.session))
            .arg(Paths::from_env().sessions_dir());
        match status(cmd.args(args)) {
            Err(c) if c > 1 => Err(2),
            other => other,
        }
    }

    fn sync(&self, owner: &[u8]) -> Run {
        status(self.script("tmux-agents-project-sync").arg(os(owner)))
    }
}

pub(super) fn warn(parts: &[&[u8]]) {
    let _ = std::io::stderr().write_all(&parts.concat());
}

fn main(args: &[OsString]) -> Run {
    let first = args.first().map(|a| a.as_bytes());
    if matches!(first, Some(b"-h" | b"--help")) {
        print!("{HELP}");
        return Ok(());
    }
    let caller_inside = !var("TMUX").is_empty();
    let mut c = Ctx::load()?;
    match first {
        Some(b"diff") => c.diff(&args[1..]),
        Some(op @ (b"set" | b"unset" | b"add" | b"list")) => {
            let mut cmd = c.script("tmux-agents-project-config");
            let err = cmd
                .arg(os(op))
                .arg(&c.read)
                .arg(&c.write)
                .args(&args[1..])
                .exec();
            warn(&[&c.prog, b": ", err.to_string().as_bytes(), b"\n"]);
            Err(spawned(err))
        }
        _ => c.open(args, caller_inside),
    }
}

pub fn run(args: &[OsString]) -> Outcome {
    Some(match main(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => ExitCode::from(code),
    })
}
