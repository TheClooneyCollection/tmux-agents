//! `tmux-agents open` over a fake world, transcribed from open.sh: the
//! newest client, popups for hidden sessions, quoting, and refusals that
//! never touch tmux.

use super::{newest, open, popup};
use ta_testkit::{OpenState, OpenWorld};
use ta_tmux::panes::Error;

/// A live agent pane in SESSION (id and name).
fn pane(w: &mut OpenWorld, pane: &str, name: &str, session: &str, session_name: &str) {
    w.set(pane, "@agent", name);
    w.set(pane, "#{pane_dead}", "0");
    w.set(pane, "#{session_id}", session);
    w.set(pane, "#{session_name}", session_name);
}

/// caller (%1, session $1) and target (%2, session work), clients old and
/// new on $1 and one elsewhere.
fn world() -> OpenWorld {
    let clients = "old\t$1\t10\nnew\t$1\t20\nelse\t$2\t99\n".into();
    let mut w = OpenWorld {
        caller: "%1".into(),
        trusted: true,
        prefix: "agents".into(),
        viewer: vec!["/opt/bin/tmux-agents".into()],
        x: OpenState { clients },
        ..OpenWorld::default()
    };
    pane(&mut w, "%1", "caller", "$1", "work");
    pane(&mut w, "%2", "target", "$1", "work");
    w
}

/// The tmux commands run, as `tmux ARGS` call lines.
fn ran(w: &OpenWorld) -> Vec<String> {
    let calls = w.calls().into_iter();
    calls.filter(|c| c.starts_with("tmux ")).collect()
}

fn refused(w: &mut OpenWorld, name: &str, from: &str) -> Error {
    let err = open(w, name, from).expect_err("opened");
    assert!(ran(w).is_empty() && w.out.is_empty(), "{:?}", w.calls());
    err
}

#[test]
fn a_visible_target_opens_on_the_newest_matching_client() {
    let mut w = world();
    open(&mut w, "target", "caller").unwrap();
    let expected = [
        "tmux switch-client -c new -t %2",
        "tmux display-message -c new -d 4000 jumped to target · prefix + L to go back",
    ];
    assert_eq!(ran(&w), expected);
    assert_eq!(w.out, "opened target\n");
}

#[test]
fn a_hidden_target_schedules_the_viewer_in_a_popup() {
    let mut w = world();
    pane(&mut w, "%2", "target", "$9", "agents-project");
    open(&mut w, "target", "caller").unwrap();
    let [run] = &ran(&w)[..] else {
        panic!("{:?}", w.calls())
    };
    let line = "tmux run-shell -b tmux display-popup -c 'new' -E -w 90% -h 90%";
    assert!(run.starts_with(line), "{run}");
    assert!(run.contains("--view '\\''%2'\\'' '\\''new'\\'' window sub"));
    assert_eq!(w.out, "opened target in a popup\n");
    // Only a session under the configured prefix counts as hidden.
    let mut w = world();
    w.prefix = "hide".into();
    pane(&mut w, "%2", "target", "$9", "agents-project");
    open(&mut w, "target", "caller").unwrap();
    assert!(ran(&w)[0].starts_with("tmux switch-client "));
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
    w.set("%2", "#{pane_dead}", "1");
    let err = refused(&mut w, "target", "caller");
    assert_eq!(err, Error::Die("agent pane %2 is not live".into()));
    let mut w = world();
    w.panes.get_mut("%2").unwrap().shell = true;
    assert_eq!(
        refused(&mut w, "target", "caller"),
        Error::Die("%2 is a shell pane".into())
    );
    let mut w = world();
    w.caller = String::new();
    assert_eq!(refused(&mut w, "target", "missing"), Error::Fail);
}

#[test]
fn without_from_the_pane_must_be_trusted() {
    let mut w = world();
    w.trusted = false;
    assert_eq!(refused(&mut w, "target", ""), Error::Fail);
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
            pane(&mut w, "%2", "target", "$9", "agents-x");
        }
        assert_eq!(open(&mut w, "target", "caller"), Err(Error::Fail));
        assert!(w.out.is_empty());
    }
}
