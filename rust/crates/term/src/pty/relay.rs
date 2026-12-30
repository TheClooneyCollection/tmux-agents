//! The pty half of `relay` and the `run` body around it.

use super::sys::{self, isatty, os, read, set_winsize, winsize, Child, Signals};
use libc::{c_int, c_void, pid_t};
use std::{
    io::{self, Write},
    mem,
    os::fd::{AsRawFd, RawFd},
    ptr,
    time::Instant,
};

/// Relay state the socket half shares.
pub struct Io {
    pub pid: pid_t,
    pub master: RawFd,
    /// Bytes waiting for the pty master.
    pub outgoing: Vec<u8>,
    /// The emulator size: 24 by 80 until a usable tty size arrives.
    pub rows: u16,
    pub cols: u16,
    /// Stdin has not reached EOF.
    pub keyboard: bool,
}

/// Where the socket half joins the loop. `()` is plain passthrough.
pub trait Hooks {
    /// Add descriptors to wait on. Returns a deadline and whether human
    /// keys may be read this turn.
    fn prepare(
        &mut self,
        _io: &mut Io,
        _now: Instant,
        _reads: &mut Vec<RawFd>,
        _writes: &mut Vec<RawFd>,
    ) -> io::Result<(Option<Instant>, bool)> {
        Ok((None, true))
    }
    /// Serve ready descriptors, before the master is read. Returns client
    /// keys, queued after this turn's output and before stdin keys.
    fn service(
        &mut self,
        _io: &mut Io,
        _ready: &[RawFd],
        _writable: &[RawFd],
    ) -> io::Result<Vec<u8>> {
        Ok(vec![])
    }
    /// Child output, after it reached stdout.
    fn output(&mut self, _io: &mut Io, _data: &[u8]) -> io::Result<()> {
        Ok(())
    }
    /// Client or stdin keys were queued.
    fn typed(&mut self, _io: &mut Io) {}
    /// The end of one loop turn, after the master write.
    fn after(&mut self, _io: &mut Io) -> io::Result<()> {
        Ok(())
    }
    /// The tty size was copied to the master.
    fn sized(&mut self, _cols: u16, _rows: u16) {}
    /// A stream client owns the size, so SIGWINCH is ignored.
    fn owns_size(&self) -> bool {
        false
    }
    /// The loop ended; drain clients.
    fn finish(&mut self) {}
}
impl Hooks for () {}

/// `resize(master, terminal)`.
pub fn resize(io: &mut Io, hooks: &mut dyn Hooks) -> io::Result<()> {
    if !isatty(0) {
        let size = libc::winsize {
            ws_row: io.rows,
            ws_col: io.cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        return set_winsize(io.master, &size);
    }
    set_winsize(io.master, &winsize(0)?)?;
    let size = winsize(io.master)?;
    if size.ws_col != 0 && size.ws_row != 0 {
        (io.cols, io.rows) = (size.ws_col, size.ws_row);
    }
    hooks.sized(size.ws_col, size.ws_row);
    Ok(())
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

type Ready = (Vec<RawFd>, Vec<RawFd>);

/// `select.select(reads, writes, [], timeout)`, retried on EINTR.
pub(super) fn select(
    reads: &[RawFd],
    writes: &[RawFd],
    deadline: Option<Instant>,
) -> io::Result<Ready> {
    let max = reads.iter().chain(writes).max().map_or(0, |fd| fd + 1);
    loop {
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
        match os(unsafe { libc::select(max, &mut r, &mut w, ptr::null_mut(), timeout) }) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
            Ok(_) => {}
        }
        // SAFETY: FD_ISSET reads sets select filled.
        let hit = |set: &libc::fd_set, fd: RawFd| unsafe { libc::FD_ISSET(fd, set) };
        let ready = reads.iter().copied().filter(|&fd| hit(&r, fd)).collect();
        let writable = writes.iter().copied().filter(|&fd| hit(&w, fd)).collect();
        return Ok((ready, writable));
    }
}

/// SIGWINCH resizes; every other caught signal but SIGCHLD goes to the
/// child's process group.
fn signals(io: &mut Io, hooks: &mut dyn Hooks, events: RawFd) -> io::Result<()> {
    let mut buf = [0; 4096];
    let n = read(events, &mut buf)?;
    for &sig in &buf[..n] {
        let sig = c_int::from(sig);
        if sig == libc::SIGWINCH {
            if !hooks.owns_size() {
                resize(io, hooks)?;
            }
        } else if sig != libc::SIGCHLD {
            // SAFETY: killpg only sends a signal.
            if let Err(e) = os(unsafe { libc::killpg(io.pid, sig) }) {
                if e.raw_os_error() != Some(libc::ESRCH) {
                    return Err(e);
                }
            }
        }
    }
    Ok(())
}

/// Copy one master read to stdout. `false` ends the relay.
fn pump(io: &mut Io, hooks: &mut dyn Hooks, exited: bool, left: &mut isize) -> io::Result<bool> {
    let mut buf = vec![0; 65536];
    let n = match read(io.master, &mut buf) {
        Err(e) if e.raw_os_error() == Some(libc::EIO) => return Ok(false),
        result => result?,
    };
    if n == 0 {
        return Ok(false);
    }
    if exited {
        // Bound the final drain even if a descendant keeps writing.
        *left -= n as isize;
    }
    let mut out = io::stdout().lock();
    out.write_all(&buf[..n])?;
    out.flush()?;
    hooks.output(io, &buf[..n])?;
    Ok(true)
}

fn keyboard(io: &mut Io, keys: &mut Vec<u8>) -> io::Result<()> {
    let mut buf = [0; 4096];
    let n = read(0, &mut buf)?;
    io.keyboard = n > 0;
    keys.extend_from_slice(&buf[..n]);
    Ok(())
}

fn flush(io: &mut Io) -> io::Result<()> {
    let data = io.outgoing.as_ptr().cast::<c_void>();
    // SAFETY: the buffer is valid for its length.
    let n = unsafe { libc::write(io.master, data, io.outgoing.len()) };
    match usize::try_from(n) {
        Ok(n) => drop(io.outgoing.drain(..n)),
        Err(_) => match io::Error::last_os_error() {
            e if e.kind() == io::ErrorKind::WouldBlock => {}
            e => return Err(e),
        },
    }
    Ok(())
}

/// Queue client then stdin keys, write the master, end the hooks' turn.
fn end_turn(
    io: &mut Io,
    hooks: &mut dyn Hooks,
    keys: &mut Vec<u8>,
    ready: &[RawFd],
    writable: &[RawFd],
) -> io::Result<()> {
    if ready.contains(&0) {
        keyboard(io, keys)?;
    }
    if !keys.is_empty() {
        io.outgoing.extend_from_slice(keys);
        hooks.typed(io);
    }
    if writable.contains(&io.master) {
        flush(io)?;
    }
    hooks.after(io)
}

/// The relay loop. Returns the child's wait status once it was reaped.
pub fn relay(child: &Child, events: RawFd, hooks: &mut dyn Hooks) -> io::Result<Option<c_int>> {
    let mut io = Io {
        pid: child.pid,
        master: child.master.as_raw_fd(),
        outgoing: Vec::new(),
        rows: 24,
        cols: 80,
        keyboard: true,
    };
    sys::nonblocking(io.master)?;
    resize(&mut io, hooks)?;
    let (mut status, mut left) = (None, 1 << 20);
    loop {
        let now = Instant::now();
        let (mut reads, mut writes) = (vec![io.master, events], vec![]);
        let (mut deadline, accept) = hooks.prepare(&mut io, now, &mut reads, &mut writes)?;
        // Leave human bytes queued in the outer tty while the master is backed up.
        if io.keyboard && accept && io.outgoing.len() < 65536 {
            reads.push(0);
        }
        if !io.outgoing.is_empty() {
            writes.insert(0, io.master);
        }
        // SIGCHLD wakes select; check before sleeping too. Then drain output.
        if status.is_none() {
            status = sys::wait(io.pid, libc::WNOHANG)?;
        }
        if status.is_some() {
            deadline = Some(now);
        }
        let (ready, writable) = select(&reads, &writes, deadline)?;
        if ready.contains(&events) {
            signals(&mut io, hooks, events)?;
        }
        let master = ready.contains(&io.master);
        if status.is_some() && (!master || left <= 0) {
            break;
        }
        let mut keys = hooks.service(&mut io, &ready, &writable)?;
        if master && !pump(&mut io, hooks, status.is_some(), &mut left)? {
            break;
        }
        end_turn(&mut io, hooks, &mut keys, &ready, &writable)?;
    }
    hooks.finish();
    Ok(status)
}

/// The `run` body after the fork: catch signals, raw stdin, relay, close
/// the master, restore the tty, then reap. Returns the exit code.
pub fn session(child: Child, hooks: &mut dyn Hooks) -> io::Result<i32> {
    let signals = Signals::install()?;
    let saved = if isatty(0) {
        Some(sys::setraw(0)?)
    } else {
        None
    };
    let status = relay(&child, signals.events.as_raw_fd(), hooks);
    let Child { pid, master } = child;
    drop(master);
    if let Some(saved) = &saved {
        sys::restore_tty(saved)?;
    }
    let status = match status? {
        Some(status) => status,
        None => sys::wait(pid, 0)?.unwrap_or(0),
    };
    Ok(sys::exit_code(status))
}
