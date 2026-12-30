//! `tmux-notes`: read quiet notes for the calling agent without a prompt.
use crate::adapters::{sessions_dir, Native, Real};
use crate::units::Outcome;
use std::{
    env,
    ffi::{OsStr, OsString},
    io::{self, Write},
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};
use ta_store::{notes, paths::Paths};
use ta_tmux::{
    cmd::Tmux,
    panes::{self, Env, Panes},
};

const USAGE: &str =
    "usage: tmux-notes [--from ME] [--all] [--since 10m|2h] [--keep-unread] [--count]";

pub fn run(args: &[OsString]) -> Outcome {
    if args.len() == 1 && args[0] == "--count" {
        println!("{}", fast_count());
        return Some(ExitCode::SUCCESS);
    }
    slow(args).unwrap_or_else(Some)
}

#[derive(Default)]
struct Options {
    from: OsString,
    all: bool,
    keep: bool,
    count: bool,
    after: String,
}

fn script() -> PathBuf {
    env::var_os("TMUX_AGENTS_RUST_SCRIPT")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::fallback::bin_dir().join("tmux-notes"))
}

fn die(message: &str) -> ExitCode {
    let script = script();
    let name = script.file_name().unwrap_or(OsStr::new("tmux-notes"));
    let mut err = io::stderr();
    let _ = err.write_all(name.as_bytes());
    let _ = writeln!(err, ": {message}");
    ExitCode::FAILURE
}

/// The statusline path trusts its pane: one tmux query, then file names only.
fn fast_count() -> usize {
    let pane = env::var_os("TMUX_PANE").unwrap_or_default();
    let tmux = env::var_os("TMUX").unwrap_or_default();
    if pane.is_empty() || tmux.is_empty() {
        return 0;
    }
    let output = Command::new("tmux")
        .args([OsStr::new("display-message"), "-p".as_ref(), "-t".as_ref()])
        .arg(&pane)
        .arg("#{@agent_id}")
        .stdin(Stdio::inherit())
        .stderr(Stdio::null())
        .output();
    let raw = output.ok().filter(|o| o.status.success()).map(|o| o.stdout);
    let raw = raw.unwrap_or_default();
    let id = raw.strip_suffix(b"\n").unwrap_or(&raw);
    let hex = |b: &u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    if id.len() != 13 || id[0] != b'a' || !id[1..].iter().all(hex) {
        return 0;
    }
    let id = String::from_utf8_lossy(id).into_owned();
    notes::fast_count(&notes::notes_dir(&Paths::from_env()).join(id))
}

fn since(duration: &OsStr) -> Result<String, ExitCode> {
    let invalid = || die("invalid --since duration");
    let text = duration.to_str().ok_or_else(invalid)?;
    let cut = text.char_indices().last().map_or(0, |(i, _)| i);
    let amount = &text[..cut];
    if amount.is_empty() || !amount.bytes().all(|b| b.is_ascii_digit()) || amount.len() > 8 {
        return Err(invalid());
    }
    let scale = match &text[cut..] {
        "m" => 60,
        "h" => 3600,
        _ => return Err(invalid()),
    };
    let amount: i64 = amount.parse().map_err(|_| invalid())?;
    Ok((notes::now() as i64 - amount * scale).to_string())
}

fn parse(args: &[OsString]) -> Result<Options, ExitCode> {
    let mut o = Options {
        after: "0".into(),
        ..Options::default()
    };
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.to_str().unwrap_or_default() {
            "--from" => {
                o.from = rest
                    .next()
                    .ok_or_else(|| die("--from needs a name"))?
                    .clone()
            }
            "--all" => o.all = true,
            "--keep-unread" => o.keep = true,
            "--count" => o.count = true,
            "--since" => {
                let value = rest
                    .next()
                    .ok_or_else(|| die("--since needs a duration such as 10m or 2h"))?;
                o.after = since(value)?;
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                return Err(ExitCode::SUCCESS);
            }
            _ => return Err(die(&format!("unknown argument: {}", arg.to_string_lossy()))),
        }
    }
    Ok(o)
}

/// `require_tmux`, `ensure_agent_ids`, `self_pane`, `require_agent_pane`
/// and `ensure_agent_id`, on `TMUX`'s server or the default one. `None`
/// declines: with a non-UTF-8 `--from`, the shell entry point decides.
fn identity(from: &OsStr) -> Result<Option<String>, ExitCode> {
    let Some(from) = from.to_str() else {
        return Ok(None);
    };
    let tmux = Tmux::from_env_or_plain();
    let program = "tmux-notes";
    tmux.require_tmux().map_err(|m| die(&m))?;
    let dir = sessions_dir();
    let perl = |e: io::Error| {
        eprintln!("{e}");
        ExitCode::from(e.raw_os_error().map_or(255, |c| c as u8))
    };
    ta_store::identity::ensure_agent_ids(&mut Real(&tmux), &dir, None).map_err(perl)?;
    let mut p = Panes::new(&tmux, Native(program), Env::from_env(program, from));
    let refused = |e: panes::Error| match e {
        panes::Error::Die(m) => die(&m),
        panes::Error::Fail => ExitCode::FAILURE,
    };
    let pane = p.self_pane("").map_err(refused)?;
    p.require_agent_pane(&pane).map_err(refused)?;
    let id =
        ta_store::identity::ensure_agent_id(&mut Real(&tmux), &dir, pane.as_bytes(), "", false);
    match id {
        Ok(Some(id)) => Ok(Some(id)),
        Ok(None) => Err(ExitCode::FAILURE),
        Err(e) => Err(perl(e)),
    }
}

/// A notes store failure: its message, then the shell helper's status.
pub(crate) fn failed(error: notes::Error) -> ExitCode {
    if let Some(message) = error.message() {
        eprintln!("{message}");
    }
    ExitCode::from(error.status())
}

fn slow(args: &[OsString]) -> Result<Outcome, ExitCode> {
    let o = parse(args)?;
    let Some(id) = identity(&o.from)? else {
        return Ok(None);
    };
    // Count always means unread and never advances the read cursor.
    if o.count {
        let dir = notes::prepare(&Paths::from_env(), &id).map_err(failed)?;
        let inbox = notes::Inbox::open(dir).map_err(failed)?;
        println!("{}", inbox.select(&o.after, false).len());
        return Ok(Some(ExitCode::SUCCESS));
    }
    read(&id, &o.after, o.all, o.keep).map_err(failed)?;
    Ok(Some(ExitCode::SUCCESS))
}

/// `_notes_store read`: print the selection, then mark exactly it read.
pub(crate) fn read(id: &str, after: &str, all: bool, keep: bool) -> notes::Result<()> {
    let dir = notes::prepare(&Paths::from_env(), id)?;
    let mut inbox = notes::Inbox::open(dir)?;
    let selected = inbox.select(after, all);
    let mut out = io::stdout().lock();
    let printed = out
        .write_all(notes::listing(&selected).as_bytes())
        .and_then(|()| out.flush());
    // Only mark the exact successfully printed snapshot, never later arrivals.
    if let Err(e) = printed {
        if e.kind() == io::ErrorKind::BrokenPipe {
            // SAFETY: restoring the default action and raising it mirrors Perl,
            // which dies from SIGPIPE while flushing its buffered listing.
            unsafe {
                libc::signal(libc::SIGPIPE, libc::SIG_DFL);
                libc::raise(libc::SIGPIPE);
            }
        }
        return Err(notes::died("notes output", e));
    }
    match selected.last().filter(|_| !keep) {
        Some(last) => inbox.advance(&notes::perl_num(last.id)),
        None => Ok(()),
    }
}

/// `notes_start_digest`: start the receiver's idle observer after a publish.
/// The observer is this binary's `notes-digest` unit, quiet as the shell
/// helper ran it; the script must still be installed and executable.
pub fn start_digest(bin: &Path, receiver: &str) {
    let script = bin.join("tmux-agents-notes-digest.sh");
    let executable = script
        .metadata()
        .is_ok_and(|m| m.permissions().mode() & 0o111 != 0);
    if !executable || crate::cmd::notes_digest::find_pane(receiver).is_empty() {
        return;
    }
    let Ok(exe) = env::current_exe() else { return };
    let _ = Command::new(exe)
        .args(["notes-digest", "--start", receiver])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
