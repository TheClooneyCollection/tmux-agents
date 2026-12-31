use super::*;
#[test]
fn focus_rotates_only_between_urgent_rows() {
    let make = |name, wait| {
        row(&format!("%1\t{name}\t0\tworking\tagents-projects-abcdefghijk\t-\treading\t%0\t-\t{wait}\t0\t1\t0\t0\tchild"),"agents-",100).unwrap()
    };
    let rows = [
        make("worker", "-"),
        make("first", "20"),
        make("second", "80"),
    ];
    let a = render(&rows, "SPIN", 100, 60);
    assert!(a.contains("✉ second: message waiting · waiting on child"));
    assert!(!a.contains(",blink"));
    assert!(a.contains("abcdefghi…#[default]"));
    assert!(a.contains("✉ 2 "));
    assert!(a.contains("SPIN 1"));
    let b = render(&rows, "SPIN", 104, 60);
    assert!(b.contains(",blink] ✉ first:"));
}

// ---- the chip and --status over a fake world, transcribed from
// member-ui, live-waiting, codex-startup and done-report-ui ----

use ta_testkit::ChipWorld;

/// A chip-format pane row (before the live wait column).
struct Pane {
    id: &'static str,
    name: &'static str,
    dead: bool,
    state: &'static str,
    session: &'static str,
    perm: &'static str,
    activity: &'static str,
    parent: &'static str,
    attention: &'static str,
    waiting: &'static str,
    member: bool,
}

const HELPER: Pane = Pane {
    id: "%2",
    name: "helper",
    dead: false,
    state: "running",
    session: "agents-project",
    perm: "-",
    activity: "-",
    parent: "%0",
    attention: "-",
    waiting: "-",
    member: false,
};

impl Pane {
    fn line(&self) -> String {
        let b = |v: bool| if v { "1" } else { "0" };
        let p = self;
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t1\t0\t0\n",
            p.id,
            p.name,
            b(p.dead),
            p.state,
            p.session,
            p.perm,
            p.activity,
            p.parent,
            p.attention,
            p.waiting,
            b(p.member)
        )
    }
}

fn world(panes: &[Pane]) -> ChipWorld {
    let panes = panes.iter().map(Pane::line).collect();
    ChipWorld {
        panes: Ok(panes),
        ..ChipWorld::default()
    }
}

#[test]
fn each_state_counts_in_its_project() {
    for (state, counter, focus) in [
        ("running", "SPIN 1", "SPIN helper: starting"),
        ("idle", "○ 1", "#[fg=colour244]○ helper: idle"),
        ("done", "✓ 1", "✓ helper: done"),
    ] {
        let mut w = world(&[Pane { state, ..HELPER }]);
        let line = chip(&mut w, None).unwrap();
        assert!(line.contains("#[fg=colour250]project#[default] "), "{line}");
        assert!(
            line.contains(counter) && line.contains(focus),
            "{state}: {line}"
        );
    }
    let mut w = world(&[Pane {
        activity: "reading",
        ..HELPER
    }]);
    assert!(chip(&mut w, None).unwrap().contains("SPIN helper: reading"));
}

#[test]
fn a_quiet_member_is_neither_counted_nor_focused() {
    let member = Pane {
        id: "%1",
        name: "member",
        member: true,
        ..HELPER
    };
    let helper = Pane {
        parent: "%1",
        ..HELPER
    };
    let mut w = world(&[member, helper]);
    let line = chip(&mut w, None).unwrap();
    assert!(
        line.contains("SPIN 1") && !line.contains("member:"),
        "{line}"
    );
}

#[test]
fn attention_wins_the_focus_and_blinks_once_stale() {
    let perm = Pane {
        id: "%3",
        name: "asker",
        perm: "990",
        ..HELPER
    };
    let mut w = world(&[HELPER, perm]);
    let line = chip(&mut w, None).unwrap();
    assert!(
        line.contains("#[fg=white,bg=red,bold] ⚠ asker: NEEDS PERMISSION #[default]"),
        "{line}"
    );
    assert!(
        line.contains(" #[fg=white,bg=red,bold] ⚠ 1 #[default]"),
        "{line}"
    );
    w.now = 1050;
    let line = chip(&mut w, None).unwrap();
    assert!(
        line.contains("#[fg=white,bg=red,bold,blink] ⚠ asker"),
        "{line}"
    );
    w.settings
        .insert("@tmux_agents_blink_secs".into(), "100".into());
    assert!(
        !chip(&mut w, None).unwrap().contains(",blink"),
        "blink setting"
    );
    let needs = Pane {
        id: "%4",
        name: "stuck",
        state: "needs_you",
        attention: "1000",
        ..HELPER
    };
    let mut w = world(&[needs]);
    assert!(chip(&mut w, None).unwrap().contains("◆ stuck: NEEDS YOU"));
}

#[test]
fn a_waiting_parent_names_its_working_child() {
    let parent = Pane {
        id: "%1",
        name: "lead",
        state: "idle",
        ..HELPER
    };
    let child = Pane {
        id: "%2",
        name: "worker",
        state: "working",
        parent: "%1",
        ..HELPER
    };
    let mut w = world(&[parent, child]);
    let line = chip(&mut w, None).unwrap();
    assert!(line.contains("○ lead: idle · waiting on worker"), "{line}");
    w.now = 1004;
    let line = chip(&mut w, None).unwrap();
    assert!(
        line.contains("SPIN worker: starting#[default]"),
        "focus rotates every 4s: {line}"
    );
}

#[test]
fn the_prefix_setting_names_projects() {
    let mut w = world(&[Pane {
        session: "team-projects-tmux-agents",
        ..HELPER
    }]);
    w.settings
        .insert("@tmux_agents_session_prefix".into(), "team".into());
    let line = chip(&mut w, None).unwrap();
    assert!(
        line.contains("#[fg=colour250]tmux-agen…#[default]"),
        "{line}"
    );
    let line = chip(&mut w, Some("@@SPIN@@")).unwrap();
    assert!(
        line.contains("@@SPIN@@ helper"),
        "the daemon's template frame"
    );
    w.spin.clear();
    assert!(
        chip(&mut w, None)
            .unwrap()
            .contains(&format!("{} helper", FRAMES[0])),
        "clock frame"
    );
}

#[test]
fn no_agents_turns_the_second_status_line_off() {
    let mut w = ChipWorld::default();
    assert_eq!(chip(&mut w, None).unwrap(), "");
    assert!(w.log.is_empty(), "one status line stays");
    w.status_lines = "2".into();
    assert_eq!(chip(&mut w, None).unwrap(), "");
    assert_eq!(w.log, ["run-shell -b '/bin/tmux-agents' --chip-layout off"]);
    let mut w = ChipWorld {
        panes: Err(Error::Fail),
        ..ChipWorld::default()
    };
    assert!(chip(&mut w, None).is_err());
}

#[test]
fn status_counts_sub_agents_once_each() {
    let rows = "%1 1 0 0 0 0\n%1 1 0 0 0 0\n%2 1 0 1 0 0\n%3 1 1 0 0 0\n%4 1 0 0 1 0\n%5 0 0 0 0 0\n%6 1 0 0 1 1\n";
    let mut w = ChipWorld {
        status_panes: Ok(rows.into()),
        ..ChipWorld::default()
    };
    let (text, res) = status(&mut w);
    assert_eq!(text, "active subagents: 2 · 1 needs you · 2 done");
    assert!(res.is_ok());
    let mut w = ChipWorld {
        status_panes: Ok("%6 1 0 0 1 1\n".into()),
        ..ChipWorld::default()
    };
    assert_eq!(
        status(&mut w).0,
        "active subagents: 0",
        "members are not sub agents"
    );
    let mut w = ChipWorld {
        status_panes: Err(Error::Fail),
        ..ChipWorld::default()
    };
    let (text, res) = status(&mut w);
    assert_eq!(text, "active subagents: 0");
    assert!(res.is_err());
}
