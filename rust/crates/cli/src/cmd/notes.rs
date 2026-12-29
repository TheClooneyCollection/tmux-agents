//! `tmux-notes`: read quiet notes for the calling agent without a prompt.
use crate::units::Outcome;
use std::{
    env,
    ffi::{OsStr, OsString},
    io::{self, Write},
    os::unix::{ffi::OsStrExt, fs::PermissionsExt, process::ExitStatusExt},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};
use ta_store::{notes, paths::Paths};

const USAGE: &str =
    "usage: tmux-notes [--from ME] [--all] [--since 10m|2h] [--keep-unread] [--count]";

// The pane lookup, identity migration and allocation stay on the shell
// adapters until their own cutover. Errors keep the tmux-notes prefix.
const IDENTITY: &str = r#"set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
. "$here/lib.sh"
FROM_PANE=$1
require_tmux
ensure_agent_ids
self="$(self_pane)"
require_agent_pane "$self"
id="$(ensure_agent_id "$self")"
printf '%s\n' "$id""#;

pub fn run(args: &[OsString]) -> Outcome {
    if args.len() == 1 && args[0] == "--count" {
        println!("{}", fast_count());
        return Some(ExitCode::SUCCESS);
    }
    Some(slow(args).unwrap_or_else(|code| code))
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

fn identity(from: &OsStr) -> Result<String, ExitCode> {
    let output = Command::new("/bin/bash")
        .arg("-c")
        .arg(IDENTITY)
        .arg(script())
        .arg(from)
        .env_remove("TMUX_AGENTS_RUST_SCRIPT")
        .env_remove("TMUX_AGENTS_RUST_DIR")
        .stdin(Stdio::inherit())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| die(&format!("bash: {e}")))?;
    if !output.status.success() {
        let code = output
            .status
            .code()
            .unwrap_or(128 + output.status.signal().unwrap_or(0));
        return Err(ExitCode::from(code as u8));
    }
    let id = String::from_utf8_lossy(&output.stdout);
    Ok(id.trim_end_matches('\n').into())
}

fn failed(error: notes::Error) -> ExitCode {
    if let Some(message) = error.message() {
        eprintln!("{message}");
    }
    ExitCode::from(error.status())
}

fn slow(args: &[OsString]) -> Result<ExitCode, ExitCode> {
    let mut o = parse(args)?;
    let id = identity(&o.from)?;
    // Count always means unread and never advances the read cursor.
    if o.count {
        o.all = false;
        o.keep = true;
    }
    let dir = notes::prepare(&Paths::from_env(), &id).map_err(failed)?;
    let mut inbox = notes::Inbox::open(dir).map_err(failed)?;
    let selected = inbox.select(&o.after, o.all);
    if o.count {
        println!("{}", selected.len());
        return Ok(ExitCode::SUCCESS);
    }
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
        return Err(failed(notes::died("notes output", e)));
    }
    if let Some(last) = selected.last().filter(|_| !o.keep) {
        inbox.advance(&notes::perl_num(last.id)).map_err(failed)?;
    }
    Ok(ExitCode::SUCCESS)
}

/// `notes_start_digest`: start the receiver's idle observer after a publish.
pub fn start_digest(bin: &Path, receiver: &str) {
    let script = bin.join("tmux-agents-notes-digest.sh");
    let executable = script
        .metadata()
        .is_ok_and(|m| m.permissions().mode() & 0o111 != 0);
    if !executable || !ta_core::ids::valid_agent_id(receiver) {
        return;
    }
    let panes = Command::new("tmux")
        .args(["list-panes", "-a", "-F", "#{pane_id} #{@agent_id}"])
        .output();
    let panes = panes.map(|o| o.stdout).unwrap_or_default();
    let live = String::from_utf8_lossy(&panes)
        .lines()
        .any(|line| line.split_whitespace().nth(1) == Some(receiver));
    if live {
        let _ = Command::new(script)
            .args(["--start", receiver])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}
