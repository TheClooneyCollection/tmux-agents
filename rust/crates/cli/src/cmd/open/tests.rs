//! `tmux-agents open` over a fake world, transcribed from open.sh: the
//! newest client, popups for hidden sessions, quoting, and refusals that
//! never touch tmux.

use super::{newest, open, popup};
use ta_testkit::OpenWorld;
use ta_tmux::panes::Error;

/// caller (%1, session $1) and target (%2, session work), clients old and
/// new on $1 and one elsewhere.
fn world() -> OpenWorld {
    let mut w = OpenWorld {
        caller: Some("%1".into()),
        prefix: "agents".into(),
        viewer: vec!["/opt/bin/tmux-agents".into()],
        clients: "old\t$1\t10\nnew\t$1\t20\nelse\t$2\t99\n".into(),
        ..OpenWorld::default()
    };
    w.pane("%1", "caller", "$1", "work");
    w.pane("%2", "target", "$1", "work");
    w
}

fn words(line: &[&str]) -> Vec<String> {
    line.iter().map(|w| w.to_string()).collect()
}

fn refused(w: &mut OpenWorld, name: &str, from: &str) -> Error {
    let err = open(w, name, from).expect_err("opened");
    assert!(w.ran.is_empty() && w.out.is_empty(), "{:?}", w.ran);
    err
}

#[test]
fn a_visible_target_opens_on_the_newest_matching_client() {
    let mut w = world();
    open(&mut w, "target", "caller").unwrap();
    let flash = "jumped to target · prefix + L to go back";
    let expected = [
        words(&["switch-client", "-c", "new", "-t", "%2"]),
        words(&["display-message", "-c", "new", "-d", "4000", flash]),
    ];
    assert_eq!(w.ran, expected);
    assert_eq!(w.out, ["opened target"]);
}

#[test]
fn a_hidden_target_schedules_the_viewer_in_a_popup() {
    let mut w = world();
    w.pane("%2", "target", "$9", "agents-project");
    open(&mut w, "target", "caller").unwrap();
    let [run] = &w.ran[..] else {
        panic!("{:?}", w.ran)
    };
    assert_eq!(run[..2], ["run-shell", "-b"]);
    assert!(run[2].starts_with("tmux display-popup -c 'new' -E -w 90% -h 90%"));
    assert!(run[2].contains("--view '\\''%2'\\'' '\\''new'\\'' window sub"));
    assert_eq!(w.out, ["opened target in a popup"]);
    // Only a session under the configured prefix counts as hidden.
    let mut w = world();
    w.prefix = "hide".into();
    w.pane("%2", "target", "$9", "agents-project");
    open(&mut w, "target", "caller").unwrap();
    assert_eq!(w.ran[0][0], "switch-client");
}

#[test]
fn the_popup_line_survives_both_shells() {
    let viewer = ["/x/agent's folder/tmux-agents".to_owned()];
    let line = popup(&viewer, "target", "%2", "client's terminal");
    let sh = |script: &str| {
        let out = std::process::Command::new("/bin/sh")
            .args(["-c", script, "sh"])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    // The first shell sees `tmux ARGS`; print them one per line instead.
    let args = sh(&format!(
        "set -- {}; shift; printf '%s\\n' \"$@\"",
        &line[5..]
    ));
    let args: Vec<_> = args.lines().collect();
    let at = |flag: &str| args[args.iter().position(|a| *a == flag).unwrap() + 1];
    assert_eq!(at("-c"), "client's terminal");
    assert_eq!(at("-T"), " target  (prefix + d: back to the list) ");
    let viewer = sh(&format!(
        "set -- {}; printf '%s\\n' \"$@\"",
        args.last().unwrap()
    ));
    let viewer: Vec<_> = viewer.lines().collect();
    let expected = [
        "/x/agent's folder/tmux-agents",
        "--view",
        "%2",
        "client's terminal",
    ];
    assert_eq!(viewer[..4], expected);
    assert_eq!(viewer[4..], ["window", "sub"]);
}

#[test]
fn missing_dead_and_shell_panes_are_refused() {
    let mut w = world();
    let err = refused(&mut w, "missing", "caller");
    assert_eq!(err, Error::Die("no agent named 'missing'".into()));
    // Names match exactly; pane ids are not names.
    for name in ["targ", "%2"] {
        assert!(matches!(refused(&mut w, name, "caller"), Error::Die(_)));
    }
    let mut w = world();
    w.display
        .insert(("%2".into(), "#{pane_dead}".into()), "1".into());
    let err = refused(&mut w, "target", "caller");
    assert_eq!(err, Error::Die("agent pane %2 is not live".into()));
    let mut w = world();
    w.shells.push("%2".into());
    assert_eq!(
        refused(&mut w, "target", "caller"),
        Error::Die("%2 is a shell pane".into())
    );
    let mut w = world();
    w.caller = None;
    assert_eq!(refused(&mut w, "target", "missing"), Error::Fail);
}

#[test]
fn without_from_the_pane_must_be_trusted() {
    let mut w = world();
    w.untrusted = true;
    assert!(matches!(refused(&mut w, "target", ""), Error::Die(_)));
    open(&mut w, "target", "caller").unwrap();
    let mut w = world();
    open(&mut w, "target", "").unwrap();
}

#[test]
fn unrelated_clients_are_never_used() {
    let mut w = world();
    w.clients = "unrelated\t$2\t999\n".into();
    let err = refused(&mut w, "target", "caller");
    assert_eq!(
        err,
        Error::Die("no client showing the session of 'caller'".into())
    );
    assert_eq!(newest("only\t$1\t0\n", "$1"), "only");
    assert_eq!(newest("a\t$1\t5\nb\t$1\t5\n", "$1"), "a");
    assert_eq!(newest("a\t$1\tjunk\nb\t$1\t1\n", "$1"), "b");
}

#[test]
fn a_failed_switch_or_popup_reports_nothing() {
    for hidden in [false, true] {
        let mut w = world();
        w.failing = vec!["switch-client".into(), "run-shell".into()];
        if hidden {
            w.pane("%2", "target", "$9", "agents-x");
        }
        assert_eq!(open(&mut w, "target", "caller"), Err(Error::Fail));
        assert!(w.out.is_empty());
    }
}
