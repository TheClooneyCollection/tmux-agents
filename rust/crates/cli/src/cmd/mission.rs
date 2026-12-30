use crate::{fallback::bin_dir, units::Outcome};
use std::{
    env,
    ffi::OsString,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::atomic::{AtomicI32, Ordering},
};
use ta_core::launch::shell_quote;
use ta_core::mission::{
    cli::{self, Error, Result},
    record, tasks,
};
use ta_store::mission_store::{self as store, Update};
use ta_store::paths::Paths;
use ta_tmux::{
    cmd::Tmux,
    panes::{self, Env, Panes},
};
mod dispatch;

fn output(cmd: &mut Command) -> Result<String> {
    let out = cmd.stderr(Stdio::inherit()).output()?;
    if !out.status.success() {
        return Err(Error::Exit(out.status.code().unwrap_or(1) as u8));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .trim_end_matches('\n')
        .into())
}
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
fn directory() -> Result<PathBuf> {
    mission_directory(None).map_err(|_| Error::Exit(1))
}
fn now() -> Result<String> {
    output(Command::new("date").arg("+%s"))
}
fn limit() -> String {
    if let Ok(out) = Command::new("tmux")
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
    let out = Command::new("tmux")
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
/// `--from`, else the name of the calling pane.
fn author(a: &cli::Args) -> Result<String> {
    if !a.get("--from").is_empty() {
        return Ok(a.get("--from").into());
    }
    calling_pane().map_err(|e| match e {
        panes::Error::Die(s) => Error::Message(s),
        panes::Error::Fail => Error::Exit(1),
    })
}
/// `require_trusted_pane; require_tmux; pane_name "$(self_pane)"`.
fn calling_pane() -> panes::Result<String> {
    let host = crate::adapters::Native("tmux-agents-mission");
    let env = Env::from_env("tmux-agents-mission", "");
    // Without TMUX the pane is never trusted, so bash stops at the first
    // check before running tmux; the placeholder server is never called.
    let tmux = Tmux::from_env().or_else(|_| Tmux::named("default"));
    let tmux = tmux.map_err(|_| panes::Error::Fail)?;
    let mut p = Panes::new(&tmux, host, env);
    p.require_trusted_pane("")?;
    tmux.require_tmux().map_err(panes::Error::Die)?;
    let pane = p.self_pane("")?;
    let from = p.pane_name(&pane);
    if from.is_empty() {
        return Err(panes::Error::Die(
            "this pane has no name; pass --from ME".into(),
        ));
    }
    Ok(from)
}
fn task(words: &[String]) -> Result<()> {
    let a = tasks::parse(words)?;
    let directory = directory()?;
    let dir = directory.as_path();
    if a.command == "list" {
        let rows = store::read_tasks(&store::existing(dir, a.args[0])?)?;
        let listing = tasks::list(
            &rows,
            &a,
            &registration(),
            &env::var("TMUX_AGENTS_ID").unwrap_or_default(),
        )?;
        io::stdout().write_all(&record::encode(&listing))?;
    } else {
        let result = store::change_tasks(dir, &a, now, registration)?;
        if !result.is_empty() {
            io::stdout().write_all(&record::encode(&format!("{result}\n")))?
        }
    }
    Ok(())
}
/// Saves the change under the writer lock; `None` once `add` has printed the new mission.
fn save(dir: &Path, a: &mut cli::Args, author: &str) -> Result<Option<(String, String)>> {
    let _guard = store::writer(dir)?;
    check_signal(&PENDING)?;
    if a.command == "add" {
        println!("{}", store::create(dir, author, a, &now()?)?);
        return Ok(None);
    }
    let path = store::existing(dir, a.args[0])?;
    if a.command == "done" {
        a.edits.push(("status".into(), "done".into()))
    }
    let kind = match a.command {
        "log" => a.get("--kind").to_owned(),
        "done" => "done".into(),
        _ => String::new(),
    };
    Ok(Some(
        Update {
            author,
            now: &now()?,
            kind: &kind,
            body: a.args.get(1).copied().unwrap_or(""),
            edits: std::mem::take(&mut a.edits),
            docs: std::mem::take(&mut a.docs),
        }
        .save(&path)?,
    ))
}
fn notify(a: &cli::Args, author: &str, text: &str) -> Result<()> {
    check_signal(&PENDING)?;
    let mode = if a.has("--notice") {
        "--notice"
    } else {
        "--note"
    };
    let peer = a.get("--notify");
    if !dispatch(&PENDING, || {
        Command::new(bin_dir().join("tmux-ask"))
            .args(["--from", author, mode, peer, text])
            .env("TMUX_ASK_SKIP_AUTO_LOG", "1")
            .status()
            .map(|s| s.success())
    })? {
        return Err(format!(
            "mission saved, but notification to '{peer}' failed; retry the notification only"
        )
        .into());
    }
    Ok(())
}
fn execute(words: &[String]) -> Result<()> {
    if words.first().is_some_and(|w| w == "task") {
        return task(&words[1..]);
    }
    let mut a = cli::parse(words, store::worktree, dispatch::branch)?;
    let text = dispatch::text(&a)?;
    let author = author(&a)?;
    let directory = directory()?;
    let dir = directory.as_path();
    if a.command == "list" {
        io::stdout().write_all(&store::listing(dir, a.has("--all"), a.has("--tsv"))?)?;
        return Ok(());
    }
    let mid = a.args[0];
    if a.command == "show" {
        let path = store::existing(dir, mid)?;
        io::stdout().write_all(&store::show(
            &path,
            a.get("--log").parse().unwrap_or(usize::MAX),
            &limit(),
        )?)?;
        return Ok(());
    }
    if a.command == "send" {
        return dispatch::send(dir, &PENDING, &a, &author, &text);
    }
    let Some((old, new)) = save(dir, &mut a, &author)? else {
        return Ok(());
    };
    let done = a.command == "done";
    let text = if done {
        format!("{mid} done: {}", a.args.get(1).copied().unwrap_or(""))
    } else {
        format!("{mid} status: {old} -> {new}")
    };
    if a.command == "log" && old != new {
        println!("{text}")
    }
    if a.has("--notify") && (done || old != new) {
        notify(&a, &author, &text)?;
    }
    Ok(())
}
fn module(args: &[OsString]) -> Result<()> {
    match args.first().and_then(|s| s.to_str()) {
        Some("--limit") => println!("{}", limit()),
        Some("usage") if args.len() > 1 => println!(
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
            let result = execute(
                &args[1..]
                    .iter()
                    .map(|s| record::decode(s.as_encoded_bytes()))
                    .collect::<Vec<_>>(),
            );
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
            println!("{s}");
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
            let command = args.get(2).and_then(|s| s.to_str()).unwrap_or_default();
            eprintln!("{}", tasks::diagnostic(command, &s));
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delivery_reports_launch_error() {
        let mut stderr = Vec::new();
        assert!(!deliver(
            &AtomicI32::new(0),
            "tmux-ask",
            || Err(io::Error::new(io::ErrorKind::NotFound, "missing helper")),
            &mut stderr
        )
        .unwrap());
        assert_eq!(stderr, b"tmux-agents-mission: tmux-ask: missing helper\n");
    }
    #[test]
    fn signal_waits_for_dispatch() {
        let flag = AtomicI32::new(0);
        for sig in [libc::SIGINT, libc::SIGTERM] {
            let mut completed = false;
            let result = deliver(
                &flag,
                "stub",
                || {
                    flag.store(sig, Ordering::SeqCst);
                    completed = true;
                    Ok(true)
                },
                io::sink(),
            );
            assert!(completed);
            assert!(matches!(result,Err(Error::Exit(code)) if code==128+sig as u8));
        }
    }
}
