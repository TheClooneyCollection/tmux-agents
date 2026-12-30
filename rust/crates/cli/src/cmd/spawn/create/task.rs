//! The new agent's task file, session id and launch gate name.

use super::super::parse::{quote_command, Args};
use super::caller::Caller;
use super::pane::Plan;
use super::{env_text, lossy, Fail};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use ta_core::message::{message_body, Envelope, Formats};

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    let read = fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut buf));
    read.expect("read /dev/urandom");
    buf
}

/// `uuidgen`, lowercased: a random version 4 UUID.
pub fn uuid() -> String {
    let mut b: [u8; 16] = random_bytes();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let part = |r: std::ops::Range<usize>| &hex[r];
    format!(
        "{}-{}-{}-{}-{}",
        part(0..8),
        part(8..12),
        part(12..16),
        part(16..20),
        part(20..32)
    )
}

/// `mktemp "${TMPDIR:-/tmp}/tmux-spawn.XXXXXX"`.
pub fn temp_file() -> Result<PathBuf, Fail> {
    let dir = env_text("TMPDIR");
    let dir = if dir.is_empty() {
        "/tmp".to_string()
    } else {
        dir
    };
    let mut template = format!("{dir}/tmux-spawn.XXXXXX\0").into_bytes();
    // SAFETY: the template is a writable NUL-terminated buffer.
    let fd = unsafe { libc::mkstemp(template.as_mut_ptr().cast()) };
    if fd < 0 {
        eprintln!("mktemp: failed to create file via template '{dir}/tmux-spawn.XXXXXX'");
        return Err(1);
    }
    // SAFETY: mkstemp returned an open descriptor this function owns.
    unsafe { libc::close(fd) };
    template.pop();
    Ok(PathBuf::from(OsStr::from_bytes(&template)))
}

/// The request the child reads as its first prompt, with the progress ask.
pub fn write_task(
    bin: &Path,
    a: &Args,
    c: &Caller,
    name: &str,
    p: &Plan,
    agent: &OsStr,
) -> Result<(), Fail> {
    let mut task = a.task.as_bytes().to_vec();
    task.extend_from_slice(
        format!(
            "\n\n(Progress: when you start, and at each major step, run \
             tmux-agent-report --from {name} \"<what you're doing, a few words>\". \
             It shows in the user's status bar.)"
        )
        .as_bytes(),
    );
    let formats = Formats::parse(&fs::read(bin.join("tmux_agents_messages.txt")).map_err(|_| 1u8)?);
    let envelope = Envelope {
        kind: "request",
        sender: c.me.as_bytes(),
        receiver: name.as_bytes(),
        token: &p.message,
        flags: b"",
        adapter: &lossy(agent),
    };
    let body = message_body(&formats, &task, &envelope).map_err(|_| 1u8)?;
    fs::write(&p.file, body).map_err(|_| 1u8)
}

/// `$RANDOM`.
fn random15() -> u16 {
    u16::from_ne_bytes(random_bytes()) & 0x7fff
}

/// `tmux-agents-spawn-$$-$RANDOM-$RANDOM`: what the child waits on.
pub fn gate() -> String {
    let pid = std::process::id();
    format!("tmux-agents-spawn-{pid}-{}-{}", random15(), random15())
}

/// The child's command line: `tmux-spawn --run` with everything it needs.
pub fn run_command(bin: &Path, agent: &OsStr, p: &Plan, gate: &str) -> OsString {
    let here = bin.join("tmux-spawn");
    let empty: &OsStr = "".as_ref();
    let words: [&OsStr; 14] = [
        here.as_ref(),
        "--run".as_ref(),
        agent,
        p.file.as_os_str(),
        p.sid.as_ref(),
        "new".as_ref(),
        p.id.as_ref(),
        p.message.as_ref(),
        gate.as_ref(),
        empty,
        empty,
        empty,
        empty,
        p.args.as_ref(),
    ];
    quote_command(&words)
}
