//! The lib.sh lookups the hooks ran under `set -euo pipefail`: a failed
//! tmux call is the hook's exit status.
use super::{sessions_dir, Result};
use std::process::{Command, Output, Stdio};

fn code(out: &Output) -> u8 {
    out.status.code().map_or(1, |c| c as u8)
}

fn text(out: &Output) -> String {
    let text = String::from_utf8_lossy(&out.stdout);
    text.trim_end_matches('\n').to_owned()
}

/// `$(tmux ARGS...)` with stderr as given.
fn query(args: &[&str], err: Stdio) -> Result<String> {
    let out = Command::new("tmux").args(args).stderr(err).output();
    let out = out.map_err(|_| 127u8)?;
    match out.status.success() {
        true => Ok(text(&out)),
        false => Err(code(&out)),
    }
}

/// One tmux call made of the given argument groups.
pub(super) fn tmux(groups: &[&[&str]]) -> Result<()> {
    let mut cmd = Command::new("tmux");
    for group in groups {
        cmd.args(*group);
    }
    let out = cmd.stdout(Stdio::piped()).output().map_err(|_| 127u8)?;
    match out.status.success() {
        true => Ok(()),
        false => Err(code(&out)),
    }
}

/// `tmux show-options -pqv -t PANE @KEY`.
pub(super) fn option(p: &str, key: &str) -> Result<String> {
    let key = format!("@{key}");
    query(&["show-options", "-pqv", "-t", p, &key], Stdio::inherit())
}

/// `pane_agent_id PANE` as a command of its own: tmux failing fails it.
pub(super) fn agent_id(p: &str) -> Result<String> {
    query(
        &["display-message", "-p", "-t", p, "#{@agent_id}"],
        Stdio::null(),
    )
}

/// `$(pane_agent_id PANE)` inside an argument: a failure reads as empty.
pub(super) fn agent_id_quiet(p: &str) -> String {
    agent_id(p).unwrap_or_default()
}

/// `record_get ID KEY`: an invalid ID returns 1, a missing record is empty.
pub(super) fn record(id: &str, key: &str) -> Result<String> {
    let value = ta_store::identity::record_get(&sessions_dir(), id, key.as_bytes());
    let value = value.ok_or(1u8)?;
    Ok(String::from_utf8_lossy(&value).into_owned())
}

/// `tmux list-panes -a -F 'FORMAT' | awk '$2 == V { print $1; exit }'`.
pub(super) fn find(value: &str, format: &str) -> Result<String> {
    let rows = query(&["list-panes", "-a", "-F", format], Stdio::inherit())?;
    let found = rows.lines().find_map(|line| {
        let mut fields = line.split_ascii_whitespace();
        let p = fields.next()?;
        (fields.next()? == value).then(|| p.to_owned())
    });
    Ok(found.unwrap_or_default())
}

/// `$(date +%s)`.
pub(super) fn now() -> String {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs()).to_string()
}

/// `$(date '+%F %T')` in local time.
pub(super) fn stamp() -> String {
    let mut buf = [0u8; 64];
    // SAFETY: time(NULL) and localtime_r write only into the locals given,
    // and strftime writes at most buf.len() bytes into buf.
    let len = unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        libc::strftime(buf.as_mut_ptr().cast(), buf.len(), c"%F %T".as_ptr(), &tm)
    };
    String::from_utf8_lossy(&buf[..len]).into_owned()
}
