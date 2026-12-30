//! `tmux-agents attach NAME` (`bin/tmux-agents-attach`): watch a direct
//! wrapper's stream; with `--input`, also take keyboard and window control.

use crate::pty::{isatty, setraw, winsize, Error, Result};
use libc::{c_int, c_void};
use std::{
    fs::File,
    io::{self, Read, Write},
    mem::{self, ManuallyDrop},
    os::fd::{AsRawFd, FromRawFd, RawFd},
    os::unix::net::UnixStream,
    path::PathBuf,
    ptr,
    sync::atomic::{AtomicI32, Ordering::Relaxed},
    time::{Duration, Instant},
};
use ta_core::json::Value;
use ta_store::{
    lock,
    mailbox::same_user,
    paths::Paths,
    registry::{self as reg, get, Probe, Records},
};

/// Ctrl-] ends the session.
const DETACH: u8 = 0x1d;
const ALT_SCREEN: &[u8] = b"\x1b[?1049h";
/// Undo the modes an agent may have left on, then leave the alternate screen.
const RESET: &[u8] = b"\x18\x1b[?2026l\x1b[?2004l\x1b[?1004l\x1b[?1000l\x1b[?1002l\
\x1b[?1003l\x1b[?1006l\x1b[<u\x1b[?1l\x1b[?25h\x1b[?7h\x1b[?6l\x1b[r\x1b[0m\x1b[?1049l";
const CAUGHT: [c_int; 5] = [
    libc::SIGWINCH,
    libc::SIGHUP,
    libc::SIGINT,
    libc::SIGTERM,
    libc::SIGQUIT,
];

fn os(result: c_int) -> io::Result<c_int> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

/// Retry `op` on EINTR, as Python does for every call here.
fn retry<T>(mut op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    loop {
        match op() {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => return result,
        }
    }
}

/// A borrowed descriptor as a `File`, never closed here.
fn fd_file(fd: RawFd) -> ManuallyDrop<File> {
    // SAFETY: the descriptor stays open for the process; ManuallyDrop
    // keeps it from being closed.
    ManuallyDrop::new(unsafe { File::from_raw_fd(fd) })
}

fn decline() -> Error {
    Error::Registry(reg::Error::Decline)
}

/// Lock and registry I/O errors: Python's text names the file, so only the
/// lock timeout (whose text matches) is reported here; the rest decline.
fn lookup_error(error: io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::TimedOut => Error::Io(error),
        _ => decline(),
    }
}

/// `address(name)`: the socket path of the one live wrapper named `name`.
fn address(name: &str) -> Result<PathBuf> {
    let registry = Paths::from_env().state_root().join("registry");
    let guard = lock::locked(&registry.join(".lock"), true).map_err(lookup_error)?;
    let live = reg::registrations(&registry, &Records::new(), &Probe::system());
    drop(guard);
    let live = live.map_err(|e| match e {
        reg::Error::Io(e) => lookup_error(e),
        e => Error::Registry(e),
    })?;
    let mut paths = Vec::new();
    for r in live {
        match get(&r, "name") {
            None => return Err(decline()),
            Some(Value::String(n)) if n == name => {}
            Some(_) => continue,
        }
        match get(&r, "address") {
            Some(Value::String(a)) if a.starts_with("unix:") => paths.push(PathBuf::from(&a[5..])),
            Some(Value::String(_)) => {}
            _ => return Err(decline()),
        }
    }
    let one = <[PathBuf; 1]>::try_from(paths).map(|[path]| path);
    one.map_err(|_| Error::Value(format!("expected one live wrapper named {name}")))
}

static WAKE: AtomicI32 = AtomicI32::new(-1);

extern "C" fn wake(sig: c_int) {
    let fd = WAKE.load(Relaxed);
    if fd >= 0 {
        let byte = sig as u8;
        // SAFETY: write is async-signal-safe and the byte outlives the call.
        unsafe { libc::write(fd, ptr::addr_of!(byte).cast::<c_void>(), 1) };
    }
}

/// `signal.set_wakeup_fd` on a fresh channel plus no-op handlers for
/// [`CAUGHT`]. Returns the read end and the writer that must stay open.
fn signals() -> io::Result<(UnixStream, UnixStream)> {
    let (events, writer) = UnixStream::pair()?;
    writer.set_nonblocking(true)?;
    WAKE.store(writer.as_raw_fd(), Relaxed);
    for sig in CAUGHT {
        // SAFETY: a zeroed sigaction with an empty mask is valid, and the
        // handler only writes one byte.
        unsafe {
            let mut action: libc::sigaction = mem::zeroed();
            action.sa_sigaction = wake as *const () as libc::sighandler_t;
            libc::sigemptyset(&mut action.sa_mask);
            os(libc::sigaction(sig, &action, ptr::null_mut()))?;
        }
    }
    Ok((events, writer))
}

fn fd_set(fds: &[RawFd]) -> io::Result<libc::fd_set> {
    // SAFETY: a zeroed fd_set is valid and FD_ZERO clears it.
    let mut set: libc::fd_set = unsafe { mem::zeroed() };
    // SAFETY: as above.
    unsafe { libc::FD_ZERO(&mut set) };
    for &fd in fds {
        if !(0..libc::FD_SETSIZE as RawFd).contains(&fd) {
            let message = "filedescriptor out of range in select()";
            return Err(io::Error::new(io::ErrorKind::InvalidInput, message));
        }
        // SAFETY: the descriptor is inside the set's range.
        unsafe { libc::FD_SET(fd, &mut set) };
    }
    Ok(set)
}

/// Readable descriptors, then writable ones as `-fd - 1`.
type Ready = Vec<RawFd>;

fn writable(fd: RawFd) -> RawFd {
    -fd - 1
}

/// One `select.select(reads, writes, [])` call. Select, not poll: macOS
/// poll does not support ttys.
fn select(reads: &[RawFd], writes: &[RawFd], deadline: Option<Instant>) -> io::Result<Ready> {
    let max = reads.iter().chain(writes).max().map_or(0, |fd| fd + 1);
    let (mut r, mut w) = (fd_set(reads)?, fd_set(writes)?);
    let mut tv;
    let timeout = match deadline {
        None => ptr::null_mut(),
        Some(deadline) => {
            let left = deadline.saturating_duration_since(Instant::now());
            tv = libc::timeval {
                tv_sec: left.as_secs() as libc::time_t,
                tv_usec: left.subsec_micros() as libc::suseconds_t,
            };
            &mut tv
        }
    };
    // SAFETY: both sets and the timeout live across the call.
    os(unsafe { libc::select(max, &mut r, &mut w, ptr::null_mut(), timeout) })?;
    // SAFETY: FD_ISSET reads sets select filled.
    let hit = |set: &libc::fd_set, fd: RawFd| unsafe { libc::FD_ISSET(fd, set) };
    let mut ready: Ready = reads.iter().copied().filter(|&fd| hit(&r, fd)).collect();
    ready.extend(
        writes
            .iter()
            .filter(|&&fd| hit(&w, fd))
            .map(|&fd| writable(fd)),
    );
    Ok(ready)
}

/// `conn.settimeout(.2); conn.sendall(pending)`: the 0.2 s cover the whole
/// send, and running out ends quietly.
fn send_final(mut conn: &UnixStream, mut data: &[u8]) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_millis(200);
    let fd = conn.as_raw_fd();
    while !data.is_empty() {
        if !retry(|| select(&[], &[fd], Some(deadline)))?.contains(&writable(fd)) {
            return Ok(());
        }
        match retry(|| conn.write(data)) {
            Ok(n) => data = &data[n..],
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// The window size frame `!HH rows cols`, when this client controls it.
fn resize(pending: &mut Vec<u8>, sizes: bool) -> io::Result<()> {
    if sizes {
        let size = winsize(0)?;
        if size.ws_row != 0 && size.ws_col != 0 {
            pending.extend(size.ws_row.to_be_bytes());
            pending.extend(size.ws_col.to_be_bytes());
        }
    }
    Ok(())
}

/// Frame keyboard `data` up to Ctrl-]; `true` once the session should end.
fn keys(data: &[u8], pending: &mut Vec<u8>, control: bool) -> bool {
    let cut = data.iter().position(|&b| b == DETACH);
    let typed = &data[..cut.unwrap_or(data.len())];
    if control && !typed.is_empty() {
        pending.extend([0, 0]);
        pending.extend((typed.len() as u16).to_be_bytes());
        pending.extend(typed);
    }
    cut.is_some() || typed.is_empty()
}

/// `relay(conn, control, events)`: stream the wrapper's screen to stdout;
/// a controlling client also sends keys and window sizes.
fn relay(mut conn: &UnixStream, control: bool, events: RawFd) -> io::Result<()> {
    let keyboard = isatty(0);
    let request = if keyboard && isatty(1) { b'I' } else { b'i' };
    let mut pending = vec![if control { request } else { b'A' }];
    let sizes = control && keyboard;
    resize(&mut pending, sizes)?;
    conn.set_nonblocking(true)?;
    let fd = conn.as_raw_fd();
    let mut buf = vec![0; 65536];
    loop {
        let mut reads = vec![events, fd];
        if keyboard && pending.len() < 65536 {
            reads.push(0);
        }
        let writes: &[RawFd] = if pending.is_empty() { &[] } else { &[fd] };
        let ready = retry(|| select(&reads, writes, None))?;
        if ready.contains(&events) {
            let n = retry(|| fd_file(events).read(&mut buf[..4096]))?;
            if buf[..n]
                .iter()
                .any(|&sig| c_int::from(sig) != libc::SIGWINCH)
            {
                return Ok(());
            }
            resize(&mut pending, sizes)?;
        }
        if ready.contains(&fd) {
            let n = retry(|| conn.read(&mut buf))?;
            if n == 0 {
                return Ok(());
            }
            fd_file(1).write_all(&buf[..n])?;
        }
        if ready.contains(&0) {
            let n = retry(|| fd_file(0).read(&mut buf[..4096]))?;
            if keys(&buf[..n], &mut pending, control) {
                return if pending.is_empty() {
                    Ok(())
                } else {
                    send_final(conn, &pending)
                };
            }
        }
        if ready.contains(&writable(fd)) {
            let n = retry(|| conn.write(&pending))?;
            pending.drain(..n);
        }
    }
}

/// One `os.write`, retried only on EINTR; a short write is not resumed.
fn write_once(data: &[u8]) -> io::Result<()> {
    retry(|| fd_file(1).write(data)).map(drop)
}

fn tcgetattr() -> io::Result<libc::termios> {
    // SAFETY: a zeroed termios is valid; tcgetattr fills it.
    let mut saved: libc::termios = unsafe { mem::zeroed() };
    // SAFETY: as above.
    os(unsafe { libc::tcgetattr(0, &mut saved) })?;
    Ok(saved)
}

/// `termios.tcsetattr(0, termios.TCSANOW, saved)`.
fn restore(saved: &libc::termios) -> io::Result<()> {
    // SAFETY: tcsetattr reads the borrowed mode.
    os(unsafe { libc::tcsetattr(0, libc::TCSANOW, saved) }).map(drop)
}

/// The `try` body: raw mode, the alternate screen, then the relay.
fn session(conn: &UnixStream, control: bool, events: RawFd, raw: bool) -> io::Result<()> {
    if raw {
        setraw(0)?;
    }
    if isatty(1) {
        write_once(ALT_SCREEN)?;
    }
    relay(conn, control, events)
}

/// Python's `ConnectionResetError` and `BrokenPipeError`: a quiet end.
fn closed(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::ECONNRESET | libc::EPIPE | libc::ESHUTDOWN)
    )
}

/// `main()` after argument parsing. `Error::Registry` means nothing has
/// run yet and Python should take the invocation.
pub fn attach(name: &str, control: bool) -> Result<()> {
    let path = address(name)?;
    let conn = match UnixStream::connect(&path) {
        // Python words these (path too long, NUL byte) differently.
        Err(e) if e.raw_os_error().is_none() => return Err(decline()),
        result => result?,
    };
    if !same_user(&conn)? {
        return Err(Error::Value("wrong socket owner".into()));
    }
    let (events, _writer) = signals()?;
    let saved = if isatty(0) { Some(tcgetattr()?) } else { None };
    let result = session(&conn, control, events.as_raw_fd(), saved.is_some());
    // The `finally`: its errors win over the relay's.
    if let Some(saved) = &saved {
        restore(saved)?;
    }
    if isatty(1) {
        write_once(RESET)?;
    }
    match result {
        Err(e) if !closed(&e) => Err(e.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_frame_typed_bytes_and_stop_at_detach() {
        let mut pending = Vec::new();
        assert!(!keys(b"ab", &mut pending, true));
        assert_eq!(pending, b"\0\0\0\x02ab");
        assert!(keys(b"c\x1dlost", &mut pending, true));
        assert_eq!(pending, b"\0\0\0\x02ab\0\0\0\x01c");
        // End of input stops; a watcher never frames keys.
        assert!(keys(b"", &mut pending, true));
        let mut watch = Vec::new();
        assert!(!keys(b"ab", &mut watch, false));
        assert!(keys(b"\x1d", &mut watch, false));
        assert!(watch.is_empty());
    }

    #[test]
    fn final_send_delivers_or_gives_up_quietly() {
        let (a, b) = UnixStream::pair().unwrap();
        send_final(&a, b"xy").unwrap();
        let mut got = [0; 2];
        (&b).read_exact(&mut got).unwrap();
        assert_eq!(&got, b"xy");
        // A peer that never reads: the send times out without an error.
        a.set_nonblocking(true).unwrap();
        let start = Instant::now();
        send_final(&a, &vec![0; 1 << 22]).unwrap();
        assert!(start.elapsed() >= Duration::from_millis(200));
    }

    #[test]
    fn select_reports_readable_then_writable() {
        let (a, b) = UnixStream::pair().unwrap();
        (&b).write_all(b"x").unwrap();
        let fd = a.as_raw_fd();
        let ready = select(&[fd], &[fd], Some(Instant::now())).unwrap();
        assert_eq!(ready, vec![fd, writable(fd)]);
        assert!(select(&[libc::FD_SETSIZE as RawFd], &[], None).is_err());
    }

    #[test]
    fn quiet_errors_are_reset_and_broken_pipe() {
        assert!(closed(&io::Error::from_raw_os_error(libc::EPIPE)));
        assert!(closed(&io::Error::from_raw_os_error(libc::ECONNRESET)));
        assert!(!closed(&io::Error::from_raw_os_error(libc::EAGAIN)));
        assert!(matches!(
            lookup_error(io::Error::from_raw_os_error(libc::EACCES)),
            Error::Registry(_)
        ));
        let timeout = io::Error::new(io::ErrorKind::TimedOut, "lock timeout");
        assert!(matches!(lookup_error(timeout), Error::Io(_)));
    }
}
