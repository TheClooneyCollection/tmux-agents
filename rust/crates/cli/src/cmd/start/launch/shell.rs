//! The launcher's process state: the environment bash would have after its
//! exports and unsets, the shared lib.sh helpers and plain `tmux` calls.
use crate::fallback::bin_dir;
use std::{
    env,
    ffi::{OsStr, OsString},
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    process::{Command, Stdio},
};

/// A failure exit status, its message already printed.
pub type Res<T> = Result<T, u8>;

pub const PROGRAM: &str = "tmux-agents-start";

/// `die MESSAGE`.
pub fn die<T>(message: impl AsRef<str>) -> Res<T> {
    eprintln!("{PROGRAM}: {}", message.as_ref());
    Err(1)
}

fn status_code(status: std::process::ExitStatus) -> u8 {
    use std::os::unix::process::ExitStatusExt;
    match (status.code(), status.signal()) {
        (Some(code), _) => code as u8,
        (None, Some(signal)) => 128 + signal as u8,
        _ => 1,
    }
}

pub struct Ctx {
    /// `$here`, absolute as `cd "$(dirname "$0")" && pwd` makes it.
    pub here: PathBuf,
    /// Exports (`Some`) and unsets (`None`) applied to every child.
    overlay: Vec<(OsString, Option<OsString>)>,
    pub codex_homes: OsString,
    pub exact: bool,
    pub dir: OsString,
    /// `$pane` once the launch has found its pane.
    pub pane: OsString,
}

impl Ctx {
    pub fn new(codex_homes: OsString, exact: bool) -> Self {
        let here = bin_dir();
        let here = std::path::absolute(&here).unwrap_or(here);
        let dir = env::current_dir().map_or_else(
            |_| env::var_os("PWD").unwrap_or_default(),
            |d| {
                env::var_os("PWD")
                    .filter(|p| PathBuf::from(p).canonicalize().ok() == d.canonicalize().ok())
                    .unwrap_or_else(|| d.into_os_string())
            },
        );
        let mut cx = Self {
            here,
            overlay: Vec::new(),
            codex_homes,
            exact,
            dir,
            pane: OsString::new(),
        };
        for key in [
            "TMUX_START_CODEX_HOMES",
            "TMUX_START_NAME_EXACT",
            "TMUX_AGENTS_RUST_SCRIPT",
            "TMUX_AGENTS_RUST_DIR",
        ] {
            cx.set(key, None);
        }
        cx
    }

    pub fn set(&mut self, key: &str, value: Option<&OsStr>) {
        self.overlay.retain(|(k, _)| k != key);
        self.overlay.push((key.into(), value.map(OsStr::to_owned)));
    }

    /// The variable as the bash process would see it now.
    pub fn var(&self, key: &str) -> Option<OsString> {
        match self.overlay.iter().find(|(k, _)| k == key) {
            Some((_, value)) => value.clone(),
            None => env::var_os(key),
        }
    }

    pub fn nonempty(&self, key: &str) -> bool {
        self.var(key).is_some_and(|v| !v.is_empty())
    }

    pub fn apply<'c>(&self, cmd: &'c mut Command) -> &'c mut Command {
        for (key, value) in &self.overlay {
            match value {
                Some(value) => cmd.env(key, value),
                None => cmd.env_remove(key),
            };
        }
        cmd
    }

    pub fn command(&self, program: impl AsRef<OsStr>) -> Command {
        let mut cmd = Command::new(program);
        self.apply(&mut cmd);
        cmd
    }

    /// The launcher's globals that helpers read: `$here`, `$codex_homes`
    /// and `$pane`.
    pub fn lib_command(&self, body: &str, args: &[&OsStr]) -> Command {
        let mut cmd = self.command("/bin/bash");
        cmd.arg("-c")
            .arg(format!(
                "set -euo pipefail\nhere=\"${{0%/*}}\" codex_homes=$1 pane=$2\nshift 2\n. \"$here/lib.sh\"\n{body}"
            ))
            .arg(self.here.join(PROGRAM))
            .arg(&self.codex_homes)
            .arg(&self.pane)
            .args(args)
            .stdin(Stdio::inherit())
            .stderr(Stdio::inherit());
        cmd
    }

    /// `x="$(BODY)"` with lib.sh sourced, `$0` the launcher, stderr shared.
    pub fn lib(&self, body: &str, args: &[&OsStr]) -> Res<Vec<u8>> {
        let out = self.lib_command(body, args).output().map_err(|_| 127u8)?;
        if !out.status.success() {
            return Err(status_code(out.status));
        }
        Ok(out.stdout)
    }

    /// BODY as a plain statement: its output reaches ours.
    pub fn call(&self, body: &str, args: &[&OsStr]) -> Res<()> {
        match run_status(&mut self.lib_command(body, args)) {
            0 => Ok(()),
            code => Err(code),
        }
    }

    /// `${KEY:-$HOME/SUFFIX}`.
    pub fn or_home(&self, key: &str, suffix: &str) -> OsString {
        self.var(key).filter(|v| !v.is_empty()).unwrap_or_else(|| {
            let mut home = self.var("HOME").unwrap_or_default();
            home.push(suffix);
            home
        })
    }

    /// `x="$(helper)"`: stdout without trailing newlines.
    pub fn lib_line(&self, body: &str, args: &[&OsStr]) -> Res<OsString> {
        self.lib(body, args).map(trimmed)
    }

    /// `tmux ARGS` with stderr shared; `(succeeded, stdout)`.
    pub fn tmux(&self, args: &[&OsStr], quiet: bool) -> (bool, OsString) {
        let mut cmd = self.command("tmux");
        cmd.args(args).stdin(Stdio::null());
        cmd.stderr(if quiet {
            Stdio::null()
        } else {
            Stdio::inherit()
        });
        match cmd.output() {
            Ok(out) => (out.status.success(), trimmed(out.stdout)),
            Err(_) => (false, OsString::new()),
        }
    }

    /// `tmux ARGS` under `set -e`: a failure exits with tmux's status.
    pub fn must(&self, args: &[&OsStr], quiet: bool) -> Res<OsString> {
        let mut cmd = self.command("tmux");
        let out = cmd
            .args(args)
            .stdin(Stdio::null())
            .stderr(if quiet {
                Stdio::null()
            } else {
                Stdio::inherit()
            })
            .output()
            .map_err(|_| 127u8)?;
        if !out.status.success() {
            return Err(status_code(out.status));
        }
        Ok(trimmed(out.stdout))
    }
}

/// Run a foreground child and return its shell status.
pub fn run_status(cmd: &mut Command) -> u8 {
    cmd.status().map_or(127, status_code)
}

/// The words, then `rest` verbatim, as one tmux argv.
pub fn argv<'a>(words: &'a str, rest: &[&'a OsStr]) -> Vec<&'a OsStr> {
    let mut all: Vec<&OsStr> = words.split(' ').map(OsStr::new).collect();
    all.extend_from_slice(rest);
    all
}

pub fn trimmed(mut out: Vec<u8>) -> OsString {
    let keep = out.len() - out.iter().rev().take_while(|&&b| b == b'\n').count();
    out.truncate(keep);
    std::os::unix::ffi::OsStringExt::from_vec(out)
}

/// `$(tty 2>/dev/null || true)`.
pub fn tty() -> OsString {
    // SAFETY: ttyname returns a pointer to static storage or null.
    let name = unsafe { libc::ttyname(0) };
    if name.is_null() {
        return "not a tty".into();
    }
    // SAFETY: a non-null ttyname result is a NUL-terminated string.
    let bytes = unsafe { std::ffi::CStr::from_ptr(name) }.to_bytes();
    OsStr::from_bytes(bytes).to_owned()
}

/// `[ -t FD ]`.
pub fn is_tty(fd: i32) -> bool {
    // SAFETY: isatty takes no pointers.
    unsafe { libc::isatty(fd) == 1 }
}

/// `KEY=VALUE` as one argument.
pub fn assign(key: &str, value: &OsStr) -> OsString {
    let mut pair = OsString::from(format!("{key}="));
    pair.push(value);
    pair
}

/// `${path##*/}`.
pub fn base(path: &OsStr) -> &OsStr {
    let bytes = path.as_bytes();
    OsStr::from_bytes(bytes.rsplit(|&b| b == b'/').next().unwrap_or(bytes))
}
