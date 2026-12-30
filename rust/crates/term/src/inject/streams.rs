//! Stream clients of the wrapper socket (`Streams` in
//! `bin/tmux-agents-run`). Times are seconds on the relay's monotonic clock.

use crate::{
    emulator::Terminal,
    pty::{set_winsize, Io},
};
use std::{
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, RawFd},
        unix::net::UnixStream,
    },
    time::{Duration, Instant},
};

/// Python's `BlockingIOError`, plus the EINTR it retries.
pub(super) fn blocked(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}

pub(super) struct Stream {
    pub(super) conn: UnixStream,
    /// `None` until the first repaint is admitted.
    pub(super) buf: Option<Vec<u8>>,
}

/// A watches, I takes tty control, i takes non-tty control. Client frames
/// are `!HH` rows and cols, or 0 and a key length.
#[derive(Default)]
pub(super) struct Streams {
    pub(super) pending: Vec<Stream>,
    pub(super) owner: Option<RawFd>,
    pub(super) owner_tty: bool,
    frame: Vec<u8>,
}

impl Streams {
    pub(super) fn add(&mut self, conn: UnixStream, writable: bool, tty: bool) {
        if writable {
            self.owner = Some(conn.as_raw_fd());
            self.owner_tty = tty;
            self.frame.clear();
        }
        self.pending.push(Stream { conn, buf: None });
    }

    fn drop_at(&mut self, i: usize) {
        let stream = self.pending.remove(i);
        if self.owner == Some(stream.conn.as_raw_fd()) {
            self.owner = None;
            self.frame.clear();
        }
    }

    /// The tty owner has been admitted, so it answers terminal queries.
    pub(super) fn owner_answers(&self) -> bool {
        self.owner_tty
            && self
                .pending
                .iter()
                .any(|s| Some(s.conn.as_raw_fd()) == self.owner && s.buf.is_some())
    }

    pub(super) fn prepare(
        &mut self,
        reads: &mut Vec<RawFd>,
        writes: &mut Vec<RawFd>,
        terminal: &Terminal,
        now: f64,
        accept_keys: bool,
    ) -> Option<f64> {
        let mut deadline = None;
        for stream in &mut self.pending {
            let fd = stream.conn.as_raw_fd();
            let buf = match &mut stream.buf {
                Some(buf) => buf,
                None if now < terminal.sync_until => {
                    deadline = Some(terminal.sync_until);
                    continue;
                }
                none => none.insert(terminal.repaint()),
            };
            if !buf.is_empty() {
                writes.push(fd);
            }
            if Some(fd) != self.owner || accept_keys {
                reads.push(fd);
            }
        }
        deadline
    }

    /// Send what fits. `false` if the stream was dropped.
    fn flush(&mut self, i: usize) -> bool {
        let stream = &mut self.pending[i];
        let buf = stream.buf.get_or_insert_with(Vec::new);
        match (&stream.conn).write(buf) {
            Ok(n) => drop(buf.drain(..n)),
            Err(e) if blocked(&e) => {}
            Err(_) => {
                self.drop_at(i);
                return false;
            }
        }
        // A slow observer must never stall the child or grow without bound.
        if buf.len() > 1 << 20 {
            self.drop_at(i);
            return false;
        }
        true
    }

    /// Give all clients one shared exit budget, even if a reader stalls.
    pub(super) fn drain(&mut self) {
        let deadline = Instant::now() + Duration::from_millis(200);
        loop {
            let mut fds: Vec<libc::pollfd> = self
                .pending
                .iter()
                .filter(|s| s.buf.as_ref().is_some_and(|b| !b.is_empty()))
                .map(|s| libc::pollfd {
                    fd: s.conn.as_raw_fd(),
                    events: libc::POLLOUT,
                    revents: 0,
                })
                .collect();
            let left = deadline.saturating_duration_since(Instant::now());
            if fds.is_empty() || left.is_zero() {
                return;
            }
            let ms = left.as_millis().max(1) as libc::c_int;
            // SAFETY: the array is valid for its length across the call.
            let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, ms) };
            if n < 0 && !blocked(&io::Error::last_os_error()) {
                return;
            }
            for pfd in fds.iter().filter(|p| p.revents != 0) {
                if let Some(i) = self.index(pfd.fd) {
                    self.flush(i);
                }
            }
        }
    }

    fn index(&self, fd: RawFd) -> Option<usize> {
        self.pending.iter().position(|s| s.conn.as_raw_fd() == fd)
    }

    pub(super) fn broadcast(&mut self, data: &[u8]) {
        let mut i = 0;
        while i < self.pending.len() {
            if let Some(buf) = &mut self.pending[i].buf {
                buf.extend_from_slice(data);
                if !self.flush(i) {
                    continue;
                }
            }
            i += 1;
        }
    }

    /// Read client frames and flush writable clients. Returns owner keys.
    pub(super) fn service(
        &mut self,
        io: &mut Io,
        ready: &[RawFd],
        writable: &[RawFd],
        terminal: &mut Terminal,
    ) -> io::Result<Vec<u8>> {
        let mut keys = vec![];
        let mut i = 0;
        while i < self.pending.len() {
            let fd = self.pending[i].conn.as_raw_fd();
            // A handshake consumed this readiness event. Wait for prepare()
            // to admit the new stream after any in-flight mailbox paste.
            if self.pending[i].buf.is_none() {
                i += 1;
                continue;
            }
            if ready.contains(&fd) {
                let mut data = [0; 4096];
                let n = match (&self.pending[i].conn).read(&mut data) {
                    Err(e) if blocked(&e) => {
                        i += 1;
                        continue;
                    }
                    result => result.unwrap_or(0),
                };
                if n == 0 {
                    self.drop_at(i);
                    continue;
                }
                if Some(fd) == self.owner {
                    self.frame.extend_from_slice(&data[..n]);
                    self.frames(io, terminal, &mut keys)?;
                }
            }
            if writable.contains(&fd) && !self.flush(i) {
                continue;
            }
            i += 1;
        }
        Ok(keys)
    }

    fn frames(
        &mut self,
        io: &mut Io,
        terminal: &mut Terminal,
        keys: &mut Vec<u8>,
    ) -> io::Result<()> {
        while self.frame.len() >= 4 {
            let rows = u16::from_be_bytes([self.frame[0], self.frame[1]]);
            let n = u16::from_be_bytes([self.frame[2], self.frame[3]]);
            if rows != 0 {
                if n != 0 && u32::from(rows) * u32::from(n) <= 1_000_000 {
                    let size = libc::winsize {
                        ws_row: rows,
                        ws_col: n,
                        ws_xpixel: 0,
                        ws_ypixel: 0,
                    };
                    set_winsize(io.master, &size)?;
                    terminal.resize(n.into(), rows.into());
                    (io.cols, io.rows) = (n, rows);
                }
                self.frame.drain(..4);
            } else if self.frame.len() >= 4 + usize::from(n) {
                keys.extend_from_slice(&self.frame[4..4 + usize::from(n)]);
                self.frame.drain(..4 + usize::from(n));
            } else {
                break;
            }
        }
        Ok(())
    }
}
