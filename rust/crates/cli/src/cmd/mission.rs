use crate::units::Outcome;
use std::{
    env,
    ffi::OsString,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::{AtomicI32, Ordering},
};
use ta_core::launch::shell_quote;
use ta_core::mission::{
    cli::{self, Error, Result},
    record, tasks,
};
use ta_store::mission_store as store;
use ta_store::paths::Paths;
mod dispatch;
mod execute;
mod live;
mod options;
#[cfg(test)]
mod tests;
pub use options::command;

/// `$PWD` as bash keeps it: the inherited value when it names the cwd.
pub(crate) fn pwd() -> PathBuf {
    let cwd = env::current_dir().unwrap_or_default();
    let real = cwd.canonicalize().ok();
    env::var_os("PWD")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.canonicalize().ok() == real)
        .unwrap_or(cwd)
}
/// `mission_directory [PATH]`: an empty or missing PATH is `$PWD`.
pub(crate) fn mission_directory(path: Option<&Path>) -> io::Result<PathBuf> {
    let here = pwd();
    let path = path.filter(|p| !p.as_os_str().is_empty()).unwrap_or(&here);
    Paths::from_env().mission_directory(path)
}
/// `date +%s`; `TMUX_AGENTS_MISSION_NOW` pins it for tests.
fn now() -> Result<String> {
    if let Some(now) = std::env::var_os("TMUX_AGENTS_MISSION_NOW") {
        return Ok(now.to_string_lossy().into_owned());
    }
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    Ok(since.map_or(0, |d| d.as_secs()).to_string())
}
fn limit() -> String {
    if let Ok(out) = ta_tmux::cmd::command()
        .args(["show-option", "-gqv", "@tmux_agents_interface_limit"])
        .output()
    {
        let first = out.stdout.split(|b| *b == b'\n').next().unwrap_or_default();
        if let Ok(s) = std::str::from_utf8(first) {
            if out.status.success() && record::positive(s) {
                return s.into();
            }
        }
    }
    "5".into()
}
fn registration() -> tasks::Live {
    let out = ta_tmux::cmd::command()
        .args([
            "list-panes",
            "-a",
            "-F",
            "#{pane_dead}\t#{@agent_id}\t#{@agent}",
        ])
        .output();
    out.map(|o| tasks::registration(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}

// Do not unwind while a directory lock is held or interrupt a notification.
static PENDING: AtomicI32 = AtomicI32::new(0);
extern "C" fn remember(sig: i32) {
    PENDING.store(sig, Ordering::SeqCst)
}
fn check_signal(flag: &AtomicI32) -> Result<()> {
    match flag.swap(0, Ordering::SeqCst) {
        0 => Ok(()),
        sig => Err(Error::Exit(128 + sig as u8)),
    }
}
fn dispatch(flag: &AtomicI32, action: impl FnOnce() -> io::Result<bool>) -> Result<bool> {
    let result = action();
    check_signal(flag)?;
    Ok(result?)
}
fn module(args: &[OsString]) -> Result<()> {
    match args.first().and_then(|s| s.to_str()) {
        Some("--limit") => outln!("{}", limit()),
        Some("usage") if args.len() > 1 => outln!(
            "{} {}",
            record::helpers(&store::read(Path::new(&args[1]))?),
            limit()
        ),
        Some("run") => {
            for sig in [libc::SIGINT, libc::SIGTERM] {
                // SAFETY: the handler only stores the received signal in a lock-free atomic.
                unsafe {
                    libc::signal(sig, remember as *const () as libc::sighandler_t);
                }
            }
            let words: Vec<_> = args[1..]
                .iter()
                .map(|s| record::decode(s.as_encoded_bytes()))
                .collect();
            let tmux = ta_tmux::cmd::Tmux::from_env_or_plain();
            let mut live = live::Live::new(&tmux, "tmux-agents-mission", "", ());
            let result = execute::execute(&mut live, &words);
            check_signal(&PENDING)?;
            result?;
        }
        _ => {}
    }
    Ok(())
}
pub fn run(args: &[OsString]) -> Outcome {
    let status = match module(args) {
        Ok(()) => 0,
        Err(Error::Help(s)) => {
            outln!("{s}");
            0
        }
        Err(Error::Exit(n)) => n,
        Err(Error::Plain(s)) => {
            eprintln!("{s}");
            1
        }
        Err(Error::Message(s)) => {
            eprintln!("tmux-agents-mission: {s}");
            1
        }
        Err(Error::Usage(s)) => {
            eprint!("{s}");
            2
        }
        Err(Error::Invalid(k, v)) => {
            let quoted = String::from_utf8_lossy(&shell_quote(v.as_bytes())).into_owned();
            eprintln!("tmux-agents-mission: {k} must not contain tab, LF or CR (got {quoted})");
            1
        }
    };
    Some(ExitCode::from(status))
}

// Send can continue after a failed helper launch, unlike a notification.
pub fn deliver(
    flag: &AtomicI32,
    name: &str,
    action: impl FnOnce() -> io::Result<bool>,
    mut stderr: impl Write,
) -> Result<bool> {
    match dispatch(flag, action) {
        Err(Error::Message(message)) => {
            writeln!(stderr, "tmux-agents-mission: {name}: {message}")?;
            Ok(false)
        }
        result => result,
    }
}
