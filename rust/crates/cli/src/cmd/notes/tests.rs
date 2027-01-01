//! `tmux-notes` over a fake caller and a real notes store in a temporary
//! state root, transcribed from notes and notes-count: listing, the read
//! cursor, `--keep-unread`, `--all`, `--since`, both counts and failures.

use super::{main, since};
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::process::ExitCode;
use ta_store::notes::{self, NewNote};
use ta_testkit::NotesWorld;

const ME: &str = "a000000000002";
const SENDER: &str = "a000000000001";

struct Box {
    _dir: tempfile::TempDir,
    world: NotesWorld,
}

fn inbox() -> Box {
    let dir = tempfile::tempdir().unwrap();
    let mut world = NotesWorld::notes(dir.path().into(), ME);
    world.now = notes::now();
    Box { _dir: dir, world }
}

impl Box {
    fn write(&self, message_id: &str, text: &str, age: f64) {
        let at = notes::time_text(self.world.now - age);
        let note = NewNote {
            from_id: SENDER,
            from_name: "sender",
            message_id,
            at: Some(&at),
            text,
        };
        notes::write(&ta_tmux::ports::Notes::paths(&self.world), ME, &note).unwrap();
    }
    fn run(&mut self, args: &[&str]) -> Option<ExitCode> {
        self.world.out.clear();
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        main(&mut self.world, &args)
    }
    fn read(&mut self, args: &[&str]) -> String {
        assert_eq!(
            self.run(args),
            Some(ExitCode::SUCCESS),
            "{}",
            self.world.err
        );
        self.world.out.clone()
    }
    fn count(&mut self) -> String {
        self.read(&["--count", "--from", "me"])
    }
}

#[test]
fn reading_lists_by_sender_then_marks_the_snapshot_read() {
    let mut b = inbox();
    b.write("m000000000001", "quiet first", 30.0);
    assert_eq!(b.count(), "1\n");
    let listed = b.read(&["--keep-unread"]);
    assert!(listed.starts_with("sender:\n  "), "{listed}");
    assert!(
        listed
            .trim_end()
            .ends_with(" 1 [m000000000001] quiet first"),
        "{listed}"
    );
    assert_eq!(b.count(), "1\n");
    assert_eq!(b.read(&[]), listed);
    assert_eq!(b.count(), "0\n");
    assert_eq!(b.read(&[]), "");
    // --all includes read notes and never rewinds the cursor.
    assert!(b.read(&["--all"]).contains("quiet first"));
    assert_eq!(b.count(), "0\n");
}

#[test]
fn since_filters_by_publication_time() {
    let mut b = inbox();
    b.write("m000000000001", "old but retained", 7200.0);
    b.write("m000000000002", "recent", 60.0);
    let recent = b.read(&["--since", "10m", "--keep-unread"]);
    assert!(recent.contains("recent") && !recent.contains("old but retained"));
    assert_eq!(b.read(&["--count", "--since", "2h"]), "2\n");
    assert!(b.read(&[]).contains("old but retained"));
    for bad in ["bananas", "1d", "m", "123456789m", "-5m"] {
        assert_eq!(
            since(bad.as_ref(), 7200.0),
            Err("invalid --since duration"),
            "{bad}"
        );
    }
    assert_eq!(since("2h".as_ref(), 7200.0).as_deref(), Ok("0"));
    assert_eq!(since("10m".as_ref(), 7200.0).as_deref(), Ok("6600"));
}

#[test]
fn a_failed_listing_leaves_the_notes_unread() {
    let mut b = inbox();
    b.write("m000000000001", "kept", 30.0);
    b.world.broken = Some(std::io::ErrorKind::Other);
    assert_ne!(b.run(&[]), Some(ExitCode::SUCCESS));
    assert!(b.world.err.contains("notes output"), "{}", b.world.err);
    b.world.broken = None;
    assert_eq!(b.count(), "1\n");
}

#[test]
fn identity_failures_end_before_the_store() {
    let mut b = inbox();
    b.world.id = Err(3);
    assert_eq!(b.run(&["--count", "--from", "me"]), Some(ExitCode::from(3)));
    assert!(b.world.out.is_empty());
    // A shell pane is refused before its ID is claimed.
    b.world.panes.get_mut("%1").unwrap().shell = true;
    assert_eq!(b.run(&["--from", "me"]), Some(ExitCode::from(1)));
    assert_eq!(b.world.err, "tmux-notes: %1 is a shell pane\n");
    assert_eq!(b.world.calls(), ["ensure_ids", "claim %1", "ensure_ids"]);
    b.world.panes.get_mut("%1").unwrap().shell = false;
    // A non-UTF-8 --from is left to the shell entry point.
    let bad = OsString::from_vec(b"\xff".to_vec());
    let args = [OsString::from("--from"), bad];
    assert_eq!(main(&mut b.world, &args), None);
    // An invalid agent ID is refused without creating storage.
    b.world.id = Ok("bogus".into());
    assert_ne!(b.run(&[]), Some(ExitCode::SUCCESS));
    assert!(!notes::notes_dir(&ta_tmux::ports::Notes::paths(&b.world)).exists());
}

#[test]
fn the_statusline_count_trusts_its_pane() {
    let mut b = inbox();
    assert_eq!(b.read(&["--count"]), "0\n");
    b.write("m000000000001", "one", 30.0);
    b.write("m000000000002", "two", 20.0);
    for raw in [
        &b"a00000000000\n"[..],
        b"b000000000002\n",
        b"A000000000002",
        b"",
    ] {
        b.world.pane_id = Some(raw.to_vec());
        assert_eq!(b.read(&["--count"]), "0\n", "{raw:?}");
    }
    b.world.pane_id = Some(format!("{ME}\n").into_bytes());
    assert_eq!(b.read(&["--count"]), "2\n");
    b.read(&["--from", "me"]);
    assert_eq!(b.read(&["--count"]), "0\n");
    // The fast path never asks for an identity.
    assert_eq!(b.world.froms, ["me"]);
}
