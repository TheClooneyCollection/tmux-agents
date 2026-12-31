//! Picker actions over a fake world, transcribed from list-ids,
//! list-scope, command-ui and shell-panes.
use super::*;
use ta_testkit::PickerWorld;

fn view(prompt: &str) -> View {
    View::parse(prompt)
}

/// A pane `%5` named `name` in `session`, window `@2`.
fn pane(w: &mut PickerWorld, id: &str, name: &str, session: &str) {
    w.answer(&format!("display-message -p -t {id} #{{@agent}}"), name);
    w.answer(
        &format!("display-message -p -t {id} #{{session_name}}"),
        session,
    );
    w.answer(&format!("display-message -p -t {id} #{{window_id}}"), "@2");
}

#[test]
fn enter_on_a_hidden_agent_opens_the_viewer_with_both_scopes() {
    let mut w = PickerWorld::default();
    pane(&mut w, "%5", "helper", "agents-main");
    accept(
        &mut w,
        "client-1",
        "enter",
        "%5",
        view("all · all windows> "),
    )
    .unwrap();
    let popup = w.effects()[0].to_owned();
    assert!(
        popup.starts_with("tmux run-shell -b sleep 0.2; tmux display-popup -c 'client-1'"),
        "{popup}"
    );
    assert!(
        popup.contains("-T ' helper  (prefix + d: back to the list) '"),
        "{popup}"
    );
    assert!(
        popup.ends_with("''\\''/bin/tmux-agents'\\'' --view %5 client-1 all all'"),
        "{popup}"
    );
    assert_eq!(w.effects().len(), 1);
}

#[test]
fn ctrl_o_or_a_visible_session_jumps_instead() {
    for (key, session) in [
        ("ctrl-o", "agents-main"),
        ("enter", "work"),
        ("enter", "agentsx"),
    ] {
        let mut w = PickerWorld::default();
        pane(&mut w, "%5", "helper", session);
        accept(&mut w, "c", key, "%5", View::default()).unwrap();
        let jumped = "tmux display-message -c c -d 4000 jumped to helper · prefix + L to go back";
        assert_eq!(
            w.effects(),
            ["tmux switch-client -c c -t %5", jumped],
            "{key} {session}"
        );
    }
    let mut w = PickerWorld {
        prefix: "team".into(),
        ..PickerWorld::default()
    };
    pane(&mut w, "%5", "helper", "team-1");
    accept(&mut w, "c", "enter", "%5", View::default()).unwrap();
    assert!(
        w.effects()[0].contains("--view %5 c window sub"),
        "the prefix setting decides"
    );
}

#[test]
fn a_closed_row_resumes_then_follows_the_reopened_pane() {
    let mut w = PickerWorld {
        resumed: Ok("%9".into()),
        ..PickerWorld::default()
    };
    pane(&mut w, "%9", "duplicate-2", "agents-x");
    accept(
        &mut w,
        "c",
        "enter",
        "closed:a000000000002",
        View::default(),
    )
    .unwrap();
    assert_eq!(w.effects()[0], "resume a000000000002");
    assert!(
        w.effects()[1].contains("--view %9 c window sub"),
        "{:?}",
        w.effects()
    );
    assert!(
        w.effects()[1].contains("' duplicate-2  (prefix"),
        "the reopened label"
    );
}

#[test]
fn a_failed_or_paneless_resume_stops_there() {
    let mut w = PickerWorld {
        resumed: Err("no record\n".into()),
        ..PickerWorld::default()
    };
    let res = accept(
        &mut w,
        "c",
        "enter",
        "closed:a000000000002",
        View::default(),
    );
    assert!(matches!(res, Err(Error::Fail)));
    assert_eq!(
        w.effects(),
        [
            "resume a000000000002",
            "tmux display-message -c c -d 6000 no record"
        ]
    );
    let mut w = PickerWorld::default();
    let res = accept(
        &mut w,
        "c",
        "enter",
        "closed:a000000000002",
        View::default(),
    );
    assert!(matches!(res, Err(Error::Fail)));
    assert_eq!(w.effects(), ["resume a000000000002"]);
}

#[test]
fn a_command_row_shows_its_output_and_reopens_the_list() {
    let mut w = PickerWorld::default();
    accept(
        &mut w,
        "c",
        "enter",
        "command:c000000000001",
        View::default(),
    )
    .unwrap();
    assert_eq!(
        w.effects(),
        ["show command:c000000000001", "reopen --client c"]
    );
}

#[test]
fn dismiss_picks_the_right_cleanup() {
    let mut w = PickerWorld::default();
    dismiss(&mut w, "closed:a000000000001").unwrap();
    dismiss(&mut w, "command:c000000000001").unwrap();
    w.answer("show-options -pqv -t %3 @shell_command_id", "c000000000002");
    dismiss(&mut w, "%3").unwrap();
    pane(&mut w, "%4", "worker", "agents-x");
    dismiss(&mut w, "%4").unwrap();
    let expected = [
        "rm a000000000001",
        "run shell --clear-command c000000000001",
        "run shell --clear-command c000000000002",
        "run dismiss worker",
    ];
    assert_eq!(w.effects(), expected);
}

#[test]
fn dismiss_refuses_bad_ids_and_outside_tmux() {
    let mut w = PickerWorld::default();
    let res = dismiss(&mut w, "closed:../x");
    assert!(matches!(res, Err(Error::Die(m)) if m == "invalid agent id: ../x"));
    let mut w = PickerWorld {
        in_tmux: false,
        ..PickerWorld::default()
    };
    assert!(matches!(
        dismiss(&mut w, "closed:a000000000001"),
        Err(Error::Die(_))
    ));
    assert!(w.log.is_empty());
}

#[test]
fn view_attaches_then_reopens_on_the_same_agent() {
    let mut w = PickerWorld::default();
    pane(&mut w, "%5", "helper", "agents-main");
    attach(&mut w, &["%5", "c", "all", "all"]).unwrap();
    let reopen = "reopen --client c --select helper --scope all --mode all";
    assert_eq!(w.effects(), ["attach agents-main @2", reopen]);
    let mut w = PickerWorld::default();
    pane(&mut w, "%5", "helper", "agents-main");
    attach(&mut w, &["%5", "c", "", ""]).unwrap();
    assert!(
        w.effects()[1].ends_with("--scope window --mode sub"),
        "defaults"
    );
}

#[test]
fn a_failing_tmux_read_stops_the_view() {
    let mut w = PickerWorld::default();
    w.failing
        .push("display-message -p -t %5 #{window_id}".into());
    assert!(matches!(attach(&mut w, &["%5", "c"]), Err(Error::Fail)));
    assert!(w.effects().is_empty(), "nothing attached");
}
