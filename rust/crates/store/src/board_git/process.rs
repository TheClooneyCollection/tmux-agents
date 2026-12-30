//! Bounded Git and child-process reads.
use std::{
    io::{ErrorKind, Read, Write},
    os::fd::AsRawFd,
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub(super) const LIMIT: usize = 1048576;

pub(super) fn run(repo: &str, args: &[&str], stdin: Option<&[u8]>) -> Option<String> {
    if repo.is_empty() || !Path::new(repo).is_dir() {
        return None;
    }
    let mut command = Command::new("git");
    command
        .args(["--no-pager", "-C", repo])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0");
    let data = bounded(command, stdin.unwrap_or_default(), Duration::from_secs(2))?;
    let text = String::from_utf8_lossy(&data).into_owned();
    Some(match text.strip_suffix('\n') {
        Some(stripped) => stripped.to_owned(),
        None => text,
    })
}

/// Run to a zero exit within `timeout`, reading stdout while it stays within 1 MiB.
/// A spawn or read failure, timeout, oversized output or nonzero exit gives `None`.
pub fn bounded(mut command: Command, stdin: &[u8], timeout: Duration) -> Option<Vec<u8>> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + timeout;
    let result = collect(&mut child, stdin, deadline);
    if !matches!(child.try_wait(), Ok(Some(_))) {
        let _ = child.kill();
    }
    let _ = child.wait();
    result
}

fn collect(child: &mut Child, stdin: &[u8], deadline: Instant) -> Option<Vec<u8>> {
    let mut input = child.stdin.take()?;
    input.write_all(stdin).ok()?;
    drop(input);
    let mut stdout = child.stdout.take()?;
    let mut data = Vec::new();
    let mut chunk = [0; 8192];
    while data.len() <= LIMIT {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() || !readable(stdout.as_raw_fd(), remaining)? {
            return None;
        }
        match stdout.read(&mut chunk) {
            Ok(0) => return wait(child, deadline)?.then_some(data),
            Ok(n) => data.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    None
}

/// Some(false) on timeout, None on a poll error.
fn readable(fd: i32, remaining: Duration) -> Option<bool> {
    let ms = remaining.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32;
    let mut poll = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        // SAFETY: one valid pollfd for the duration of the call.
        match unsafe { libc::poll(&mut poll, 1, ms) } {
            0 => return Some(false),
            n if n > 0 => return Some(true),
            _ if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted => {}
            _ => return None,
        }
    }
}

/// Popen.wait(timeout): whether it exited zero, or None once the deadline passes.
fn wait(child: &mut Child, deadline: Instant) -> Option<bool> {
    let mut delay = Duration::from_micros(500);
    loop {
        if let Some(status) = child.try_wait().ok()? {
            return Some(status.success());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return None;
        }
        thread::sleep(delay.min(remaining));
        delay = (delay * 2).min(Duration::from_millis(50));
    }
}
