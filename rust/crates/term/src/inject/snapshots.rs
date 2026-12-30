//! Snapshot clients of the wrapper socket (`Snapshots` in
//! `bin/tmux-agents-run`). Times are seconds on the relay's monotonic clock.

use super::streams::{blocked, Streams};
use crate::emulator::Terminal;
use std::{
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, RawFd},
        unix::net::UnixStream,
    },
    ptr,
};
use ta_store::mailbox::same_user;

fn min(a: Option<f64>, b: f64) -> Option<f64> {
    Some(a.map_or(b, |a| a.min(b)))
}

enum Data {
    Waiting,
    /// `P` (joined history) or `S` (physical rows).
    Asked(bool),
    Sending(Vec<u8>),
}

struct Client {
    conn: UnixStream,
    expires: f64,
    data: Data,
}

/// EOF wakes the mailbox. P requests joined history, S physical rows.
#[derive(Default)]
pub(super) struct Snapshots {
    clients: Vec<Client>,
    pub(super) streams: Streams,
}

fn text(terminal: &Terminal, peek: bool, kind: &str, waiting_prompt: bool) -> Vec<u8> {
    let mut text = terminal.screen(peek, peek);
    if !peek && terminal.trust_dialog(kind) {
        text.push_str("\nWaiting for folder trust confirmation.");
    } else if !peek && waiting_prompt {
        text.push_str("\nWaiting for an empty prompt.");
    }
    text.push('\n');
    text.into_bytes()
}

fn accept(listener: RawFd) -> io::Result<UnixStream> {
    loop {
        // SAFETY: accept with null address pointers only returns a descriptor.
        let fd = unsafe { libc::accept(listener, ptr::null_mut(), ptr::null_mut()) };
        if fd >= 0 {
            // SAFETY: the new descriptor is owned by nobody else.
            return Ok(unsafe { UnixStream::from_raw_fd(fd) });
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

/// What one ready client does next.
enum Step {
    Keep,
    Close,
    Stream(u8),
}

impl Snapshots {
    #[cfg(test)]
    pub(super) fn ask(&mut self, conn: UnixStream, expires: f64, peek: bool) {
        let data = Data::Asked(peek);
        self.clients.push(Client {
            conn,
            expires,
            data,
        });
    }

    #[cfg(test)]
    pub(super) fn sending(&self, i: usize) -> Option<&[u8]> {
        match &self.clients.get(i)?.data {
            Data::Sending(data) => Some(data),
            _ => None,
        }
    }

    pub(super) fn prepare(
        &mut self,
        reads: &mut Vec<RawFd>,
        writes: &mut Vec<RawFd>,
        terminal: &Terminal,
        now: f64,
        hint: (&str, bool),
    ) -> Option<f64> {
        let mut deadline = None;
        self.clients.retain(|c| now < c.expires);
        for client in &mut self.clients {
            let fd = client.conn.as_raw_fd();
            let mut expires = client.expires;
            match client.data {
                Data::Waiting => reads.push(fd),
                Data::Asked(_) if now < terminal.sync_until => {
                    expires = expires.min(terminal.sync_until);
                }
                Data::Asked(peek) => {
                    client.data = Data::Sending(text(terminal, peek, hint.0, hint.1));
                    writes.push(fd);
                }
                Data::Sending(_) => writes.push(fd),
            }
            deadline = min(deadline, expires);
        }
        deadline
    }

    /// Accept and serve clients. `true` wakes the mailbox check.
    pub(super) fn service(
        &mut self,
        listener: RawFd,
        ready: &[RawFd],
        writable: &[RawFd],
        now: f64,
    ) -> io::Result<bool> {
        let mut wake = false;
        if ready.contains(&listener) {
            let conn = accept(listener)?;
            let full = self.clients.len() + self.streams.pending.len() >= 64;
            if !same_user(&conn)? {
                drop(conn);
            } else if !full {
                conn.set_nonblocking(true)?;
                let (expires, data) = (now + 3., Data::Waiting);
                self.clients.push(Client {
                    conn,
                    expires,
                    data,
                });
            } else {
                wake = true;
            }
        }
        let mut i = 0;
        while i < self.clients.len() {
            match step(&mut self.clients[i], ready, writable, &mut wake) {
                Step::Keep => i += 1,
                Step::Close => drop(self.clients.remove(i)),
                Step::Stream(request) => {
                    let conn = self.clients.remove(i).conn;
                    self.streams.add(conn, request != b'A', request == b'I');
                }
            }
        }
        Ok(wake)
    }
}

fn step(client: &mut Client, ready: &[RawFd], writable: &[RawFd], wake: &mut bool) -> Step {
    let fd = client.conn.as_raw_fd();
    if ready.contains(&fd) {
        let mut request = [0];
        return match (&client.conn).read(&mut request) {
            Err(e) if blocked(&e) => Step::Keep,
            Err(_) => Step::Close,
            Ok(0) => {
                *wake = true;
                Step::Close
            }
            Ok(_) => match request[0] {
                b'A' | b'I' | b'i' => Step::Stream(request[0]),
                b'P' | b'S' => {
                    client.data = Data::Asked(request[0] == b'P');
                    Step::Keep
                }
                _ => Step::Close,
            },
        };
    }
    let Data::Sending(data) = &mut client.data else {
        return Step::Keep;
    };
    if !writable.contains(&fd) {
        return Step::Keep;
    }
    match (&client.conn).write(data) {
        Err(e) if blocked(&e) => Step::Keep,
        Err(_) => Step::Close,
        Ok(n) => {
            data.drain(..n);
            if data.is_empty() {
                Step::Close
            } else {
                Step::Keep
            }
        }
    }
}
