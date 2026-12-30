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

// The `tests/agents_attach.py` Snapshot cases, run here on the Rust leg.

fn idle() -> crate::pty::Io {
    let (pid, master, outgoing) = (0, -1, vec![]);
    crate::pty::Io {
        pid,
        master,
        outgoing,
        rows: 24,
        cols: 80,
        keyboard: true,
    }
}

fn received(peer: &mut UnixStream, len: usize) -> Vec<u8> {
    use std::io::Read;
    peer.set_read_timeout(Some(std::time::Duration::from_secs(2)))
        .unwrap();
    let mut out = vec![0; len];
    peer.read_exact(&mut out).unwrap();
    out
}

#[test]
fn repaint_resumes_split_sequences() {
    let cases: [(&[u8], &[u8]); 3] = [
        (b"\x1b[2mabc\x1b[22m\r\n\xe4", b"\xb8\xad"),
        (b"12345678", b"9"),
        (b"x\x1b[2;", b"3Hy"),
    ];
    for (data, tail) in cases {
        let mut source = Terminal::new(8, 4);
        source.observe(data, false, 1.);
        let mut client = Terminal::new(8, 4);
        client.observe(&source.repaint(), false, 1.);
        for t in [&mut source, &mut client] {
            t.observe(tail, false, 1.);
        }
        for (actual, expected) in client.grid.iter().zip(&source.grid) {
            assert_eq!(actual.cells, expected.cells, "{data:?}");
        }
        assert_eq!((client.x, client.y), (source.x, source.y), "{data:?}");
    }
}

#[test]
fn sync_defers_admission_and_disconnect_drops_owner() {
    let mut streams = Streams::default();
    let mut t = Terminal::new(80, 24);
    t.sync_until = 12.;
    let (owner, mut peer) = pair();
    let fd = owner.as_raw_fd();
    streams.add(owner, true, true);
    let (mut reads, mut writes) = (vec![], vec![]);
    assert_eq!(
        streams.prepare(&mut reads, &mut writes, &t, 11., true),
        Some(12.)
    );
    // Output during the sync window lands in the repaint, not twice.
    streams.broadcast(b"once");
    t.observe(b"once", false, 11.);
    streams.prepare(&mut reads, &mut writes, &t, 12., true);
    streams.broadcast(b"live");
    let expected = [t.repaint(), b"live".to_vec()].concat();
    assert_eq!(received(&mut peer, expected.len()), expected);
    drop(peer);
    streams.service(&mut idle(), &[fd], &[], &mut t).unwrap();
    assert_eq!(streams.owner, None);
    assert!(streams.pending.is_empty());
}

#[test]
fn exit_drain_keeps_hidden_cursor() {
    let mut streams = Streams::default();
    let mut t = Terminal::new(80, 24);
    t.observe(b"\x1b[?25l", false, 1.);
    let (watcher, mut peer) = pair();
    streams.add(watcher, false, false);
    let expected = t.repaint();
    streams.prepare(&mut vec![], &mut vec![], &t, 0., true);
    streams.drain();
    let sent = received(&mut peer, expected.len());
    assert!(sent.windows(6).any(|w| w == b"\x1b[?25l"));
    assert_eq!(streams.pending[0].buf.as_deref(), Some(b"".as_slice()));
    t.observe(b"\x1b[?25h", false, 1.);
    assert!(t.repaint().windows(6).any(|w| w == b"\x1b[?25h"));
}

#[test]
fn frames_take_admitted_owner_keys_only() {
    use std::io::Write;
    let mut streams = Streams::default();
    let mut t = Terminal::new(80, 24);
    let mut io = idle();
    let (watcher, mut watching) = pair();
    let watcher_fd = watcher.as_raw_fd();
    streams.add(watcher, false, false);
    streams.prepare(&mut vec![], &mut vec![], &t, 0., true);
    watching.write_all(b"\0\0\0\x01x").unwrap();
    assert!(streams
        .service(&mut io, &[watcher_fd], &[], &mut t)
        .unwrap()
        .is_empty());
    let (owner, mut keys) = pair();
    let fd = owner.as_raw_fd();
    streams.add(owner, true, false);
    keys.write_all(b"\0\0\0\x01z").unwrap();
    // Not admitted yet: the frame waits in the socket.
    assert!(streams
        .service(&mut io, &[fd], &[], &mut t)
        .unwrap()
        .is_empty());
    streams.prepare(&mut vec![], &mut vec![], &t, 0., true);
    assert_eq!(streams.service(&mut io, &[fd], &[], &mut t).unwrap(), b"z");
    keys.write_all(b"\0\0\0").unwrap();
    assert!(streams
        .service(&mut io, &[fd], &[], &mut t)
        .unwrap()
        .is_empty());
    keys.write_all(b"\x01x\0\0\0\x01y").unwrap();
    assert_eq!(streams.service(&mut io, &[fd], &[], &mut t).unwrap(), b"xy");
}
