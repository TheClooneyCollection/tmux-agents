//! The watch keys over a fake keyboard, transcribed from board-watch.
use super::*;
use ta_testkit::KeysWorld;

fn board(view: &'static str) -> Board {
    Board {
        view,
        ..Board::default()
    }
}

#[test]
fn no_key_within_the_delay_changes_nothing() {
    let mut b = board("current");
    let mut k = KeysWorld::default();
    assert!(!b.key(&mut k, 250).unwrap());
    assert_eq!(k.waits, [250]);
}

#[test]
fn q_quits_and_a_signal_interrupts_the_wait() {
    let mut b = board("current");
    let err = b.key(&mut KeysWorld::typed(b"q"), 0).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::ConnectionAborted);
    let mut k = KeysWorld {
        signal: true,
        ..KeysWorld::typed(b"d")
    };
    assert_eq!(
        b.key(&mut k, 0).unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
    assert!(!b.done, "the key is not read");
}

#[test]
fn d_and_a_toggle_and_refresh() {
    let mut b = board("current");
    assert!(b.key(&mut KeysWorld::typed(b"d"), 0).unwrap());
    assert!(b.done);
    assert!(b.key(&mut KeysWorld::typed(b"a"), 0).unwrap());
    assert!(b.all);
    assert!(b.key(&mut KeysWorld::typed(b"d"), 0).unwrap());
    assert!(!b.done);
    assert!(
        !b.key(&mut KeysWorld::typed(b"x"), 0).unwrap(),
        "unknown keys do nothing"
    );
}

#[test]
fn view_keys_switch_and_the_same_key_goes_back() {
    let mut b = Board {
        cursor: 3,
        ..board("current")
    };
    assert!(
        !b.key(&mut KeysWorld::typed(b"c"), 0).unwrap(),
        "no previous view: unchanged"
    );
    assert_eq!(b.view, "current");
    for (key, view) in [
        (b'p', "current-running"),
        (b'r', "running"),
        (b'A', "projects"),
    ] {
        assert!(b.key(&mut KeysWorld::typed(&[key]), 0).unwrap());
        assert_eq!(b.view, view);
    }
    assert_eq!(
        (b.previous, b.cursor),
        ("running", 0),
        "switching resets the cursor"
    );
    assert!(b.key(&mut KeysWorld::typed(b"A"), 0).unwrap());
    assert_eq!((b.view, b.previous), ("running", "projects"));
    assert!(b.key(&mut KeysWorld::typed(b"c"), 0).unwrap());
    assert_eq!((b.view, b.previous), ("current", "running"));
}

#[test]
fn arrows_and_jk_move_the_cursor_around_the_selection() {
    let mut b = board("current");
    let keys = |b: &mut Board, bytes: &[u8]| {
        let mut k = KeysWorld {
            selection: "M2 3\n".into(),
            ..KeysWorld::typed(bytes)
        };
        let changed = b.key(&mut k, 0).unwrap();
        (changed, k.waits)
    };
    assert_eq!(keys(&mut b, b"j"), (true, vec![0]));
    assert_eq!(b.cursor, 1);
    assert_eq!(
        keys(&mut b, b"\x1b[B"),
        (true, vec![0, 50, 50]),
        "escape bytes wait 50ms"
    );
    assert_eq!(b.cursor, 2);
    keys(&mut b, b"\x1b[B");
    assert_eq!(b.cursor, 0, "wraps forward");
    keys(&mut b, b"k");
    assert_eq!(b.cursor, 2, "wraps back");
    keys(&mut b, b"\x1b[A");
    assert_eq!(b.cursor, 1);
    b.cursor = 7;
    keys(&mut b, b"j");
    assert_eq!(b.cursor, 1, "a stale cursor restarts at the top");
}

#[test]
fn a_bare_escape_reads_no_more_than_arrives() {
    let mut b = board("current");
    let mut k = KeysWorld {
        selection: "M2 3".into(),
        ..KeysWorld::typed(b"\x1b")
    };
    assert!(!b.key(&mut k, 0).unwrap());
    assert_eq!((k.waits, b.cursor), (vec![0, 50], 0));
}

#[test]
fn enter_and_space_fold_the_selected_mission() {
    let mut b = board("current");
    for key in [b"\n", b"\r", b" "] {
        let mut k = KeysWorld {
            selection: "M2 3".into(),
            ..KeysWorld::typed(key)
        };
        assert!(b.key(&mut k, 0).unwrap());
    }
    assert_eq!(b.expanded, "|M2|", "open, closed, open");
    let mut k = KeysWorld {
        selection: "M1 3".into(),
        ..KeysWorld::typed(b" ")
    };
    b.key(&mut k, 0).unwrap();
    assert_eq!(b.expanded, "|M2||M1|");
    for selection in ["", "M1 0", "M1 x"] {
        let mut k = KeysWorld {
            selection: selection.into(),
            ..KeysWorld::typed(b"j")
        };
        assert!(
            !b.key(&mut k, 0).unwrap(),
            "{selection:?}: nothing to select"
        );
    }
}
