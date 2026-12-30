//! The `tests/agents_run.py` cases that import `bin/tmux-agents-run`.
//! `test_restore` lives in `pty::tests`; the stub-driven cases run through
//! the suite's Rust leg.

use super::{snapshots::Snapshots, streams::Streams};
use crate::emulator::Terminal;
use std::os::{fd::AsRawFd, unix::net::UnixStream};

fn pair() -> (UnixStream, UnixStream) {
    let (a, b) = UnixStream::pair().unwrap();
    a.set_nonblocking(true).unwrap();
    (a, b)
}

#[test]
fn sync() {
    let mut t = Terminal::new(80, 24);
    let mut snapshots = Snapshots::default();
    let (conn, _peer) = pair();
    let fd = conn.as_raw_fd();
    snapshots.ask(conn, 13., true);
    t.observe(b"\x1b[?2026hpart", false, 10.);
    let (mut reads, mut writes) = (vec![], vec![]);
    let hint = ("stub", false);
    let deadline = snapshots.prepare(&mut reads, &mut writes, &t, 10., hint);
    assert_eq!(deadline, Some(11.));
    assert!(writes.is_empty());
    t.observe(b"ial\x1b[?2026l", false, 10.);
    snapshots.prepare(&mut reads, &mut writes, &t, 10., hint);
    assert_eq!(writes, [fd]);
    assert_eq!(snapshots.sending(0), Some(b"partial\n".as_slice()));
}

#[test]
fn prompt_hint() {
    let mut snapshots = Snapshots::default();
    let (conn, _peer) = pair();
    snapshots.ask(conn, 13., false);
    let t = Terminal::new(80, 24);
    snapshots.prepare(&mut vec![], &mut vec![], &t, 10., ("claude", true));
    let text = String::from_utf8(snapshots.sending(0).unwrap().to_vec()).unwrap();
    assert!(text.contains("Waiting for an empty prompt."));
}

#[test]
fn ordinary_output() {
    for line in ["* Loading data...", "· Loading data…"] {
        let mut t = Terminal::new(80, 24);
        t.observe(line.as_bytes(), false, 1.);
        assert!(!t.working("claude"), "{line}");
    }
}

#[test]
fn frame_controls() {
    let mut t = Terminal::new(80, 24);
    let unsafe_text = "one\x1b[201~\r\x03\t行\n\x1f";
    let clean = "one[201~\t行\n".as_bytes();
    assert_eq!(t.frame(unsafe_text), clean);
    t.observe(b"\x1b[?2004h", false, 1.);
    let framed = [b"\x1b[200~".as_slice(), clean, b"\x1b[201~"].concat();
    assert_eq!(t.frame(unsafe_text), framed);
}

#[test]
fn queries() {
    let mut t = Terminal::new(80, 24);
    assert_eq!(t.observe(b"\x1b[?200", false, 1.), b"");
    assert_eq!(
        t.observe(b"4h\x1b[6n\x1b[c\x1b[?u", false, 1.),
        b"\x1b[1;1R\x1b[?1;2c\x1b[?0u"
    );
    assert!(t.frame("").starts_with(b"\x1b[200~"));
    assert_eq!(t.observe(b"\x1b[?2004l\x1b[6n", true, 1.), b"");
    assert_eq!(t.frame("abc"), b"abc");
    let colours = t.observe(b"\x1b]10;?\x07\x1b]11;?\x07", false, 1.);
    assert_eq!(colours.windows(4).filter(|w| w == b"rgb:").count(), 2);
}

#[test]
fn streams_buffer_until_admitted_and_drop_slow_readers() {
    let mut streams = Streams::default();
    let (watcher, _w) = pair();
    let (owner, _o) = pair();
    let owner_fd = owner.as_raw_fd();
    streams.add(watcher, false, false);
    streams.add(owner, true, true);
    assert_eq!(streams.owner, Some(owner_fd));
    // Not admitted yet: a broadcast does not reach either.
    streams.broadcast(b"early");
    assert!(streams.pending.iter().all(|s| s.buf.is_none()));
    assert!(!streams.owner_answers());
    let t = Terminal::new(80, 24);
    let (mut reads, mut writes) = (vec![], vec![]);
    streams.prepare(&mut reads, &mut writes, &t, 1., false);
    // The owner's keys wait while a paste is in flight; the watcher reads.
    assert!(!reads.contains(&owner_fd));
    assert_eq!(reads.len(), 1);
    assert!(streams.owner_answers());
    // A peer that never reads is dropped once over a mebibyte.
    let big = vec![b'x'; 1 << 16];
    for _ in 0..40 {
        streams.broadcast(&big);
    }
    assert!(streams.pending.is_empty());
    assert_eq!(streams.owner, None);
}
