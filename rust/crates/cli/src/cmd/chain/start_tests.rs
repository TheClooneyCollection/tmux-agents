//! `projects_start_chain` over a fake project server, transcribed from
//! project-launchers, main-sequence-restore and chain-target: the
//! `start chain` hand-off, the named socket's environment, and the custom
//! main-sequence agent window.

use super::start::{launch, Server};
use super::Opts;
use ta_testkit::ProjectsWorld;

const PROGRAM: &str = "tmux-agents-chain";

fn server<'a>(socket: &'a str, agent: &'a str) -> Server<'a> {
    Server {
        program: PROGRAM,
        socket: socket.as_bytes(),
        agent: agent.as_bytes(),
    }
}

fn opts(target: &str, name: &str, resume: &str) -> Opts {
    Opts {
        target: target.into(),
        name: name.into(),
        resume: resume.into(),
        ..Opts::default()
    }
}

fn ok(world: &mut ProjectsWorld, s: &Server, o: &Opts) -> String {
    let pane = launch(world, s, b"/work/alpha", o).unwrap_or_else(|c| panic!("status {c}"));
    String::from_utf8(pane).unwrap()
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

#[test]
fn a_chain_starts_in_a_new_window_with_only_the_given_flags() {
    let mut w = ProjectsWorld {
        started: Ok("%5".into()),
        ..ProjectsWorld::default()
    };
    assert_eq!(ok(&mut w, &server("", ""), &opts("", "", "")), "%5");
    let o = opts("work:2", "label", "a-thread");
    ok(&mut w, &server("", ""), &o);
    let first = strings(&["start", "chain", "/work/alpha", "--new-window"]);
    let mut second = first.clone();
    second.extend(strings(&[
        "--target",
        "work:2",
        "--name",
        "label",
        "--main-resume",
        "a-thread",
    ]));
    assert_eq!(w.starts, [(first, vec![]), (second, vec![])]);
    assert!(w.tmux.is_empty() && w.warnings.is_empty());
}

#[test]
fn a_named_project_socket_passes_its_server_and_pane() {
    let mut w = ProjectsWorld {
        live: true,
        started: Ok("%9".into()),
        ..ProjectsWorld::default()
    };
    w.answer("display -p #{socket_path}", "/tmp/tmux-501/projects");
    w.answer("display -p #{pane_id}", "%3");
    assert_eq!(ok(&mut w, &server("projects", ""), &opts("", "", "")), "%9");
    let env = strings(&[
        "TMUX=/tmp/tmux-501/projects",
        "TMUX_PANE=%3",
        "FROM_PANE=%3",
    ]);
    assert_eq!(w.starts[0].1, env);
}

#[test]
fn a_dead_or_default_project_socket_starts_nothing() {
    let s = server("projects", "");
    let mut w = ProjectsWorld::default();
    assert_eq!(launch(&mut w, &s, b"/p", &opts("", "", "")), Err(1));
    for socket in ["", "/tmp/tmux-501/default"] {
        let mut w = ProjectsWorld {
            live: true,
            ..ProjectsWorld::default()
        };
        w.answer("display -p #{socket_path}", socket);
        assert_eq!(launch(&mut w, &s, b"/p", &opts("", "", "")), Err(1));
        assert_eq!(
            w.warnings,
            [format!("{PROGRAM}: unsafe named project socket")]
        );
        assert_eq!(w.tmux.len(), 1, "no pane lookup after an unsafe socket");
        assert!(w.starts.is_empty());
    }
    // A failed lookup is status 1 whatever tmux returned.
    let mut w = ProjectsWorld {
        live: true,
        ..ProjectsWorld::default()
    };
    w.answers.insert("display -p #{socket_path}".into(), Err(7));
    assert_eq!(launch(&mut w, &s, b"/p", &opts("", "", "")), Err(1));
    // The start's own failure status passes through.
    let mut w = ProjectsWorld {
        started: Err(4),
        ..ProjectsWorld::default()
    };
    assert_eq!(
        launch(&mut w, &server("", ""), b"/p", &opts("", "", "")),
        Err(4)
    );
}

const AGENT: &str = "printf CUSTOM; exec cat";

fn custom(target: &str, name: &str) -> (ProjectsWorld, String) {
    let mut w = ProjectsWorld::default();
    w.answer("display -p #{session_id}", "$2");
    let new = |t: &str, n: &str, d: &str| {
        format!("new-window -P -F #{{pane_id}}{d} -t {t} -n {n} -c /work/alpha {AGENT}")
    };
    for (t, n, d) in [
        ("$2:", "alpha", ""),
        ("test:", "alpha", " -d"),
        ("test:3", "lab", " -d"),
    ] {
        w.answer(&new(t, n, d), "%7");
    }
    let pane = ok(&mut w, &server("", AGENT), &opts(target, name, ""));
    (w, pane)
}

#[test]
fn a_custom_agent_gets_its_own_unrenamed_window() {
    let (w, pane) = custom("test", "");
    assert_eq!(pane, "%7");
    let off = |o: &str| format!("set-option -w -t %7 {o} off");
    let window =
        format!("new-window -P -F #{{pane_id}} -d -t test: -n alpha -c /work/alpha {AGENT}");
    assert_eq!(
        w.tmux,
        [window, off("automatic-rename"), off("allow-rename")]
    );
    assert!(w.starts.is_empty());
    // Without a target it opens in the caller's session, in front.
    let (w, _) = custom("", "");
    assert_eq!(w.tmux[0], "display -p #{session_id}");
    assert!(w.tmux[1].contains(" -t $2: -n alpha") && !w.tmux[1].contains(" -d "));
    let (w, _) = custom("test:3", "lab");
    assert!(w.tmux[0].contains(" -t test:3 -n lab "));
}

#[test]
fn a_custom_agent_warns_that_it_cannot_resume() {
    let mut w = ProjectsWorld::default();
    let s = server("", AGENT);
    assert_eq!(launch(&mut w, &s, b"/", &opts("t", "", "thread")), Err(1));
    let warning =
        "warning: resume is unsupported for a custom main-sequence agent command; starting fresh";
    assert_eq!(w.warnings, [warning]);
    // The root directory's window is named root.
    assert_eq!(
        w.tmux,
        [format!(
            "new-window -P -F #{{pane_id}} -d -t t: -n root -c / {AGENT}"
        )]
    );
}
