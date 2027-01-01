//! `tmux-agent-report` over a fake world, transcribed from needs-you,
//! tracking and request-hooks: option rules, progress reports, the
//! mission log, `--needs-you`, permission overlays and hook routing.

use super::parse;
use std::ffi::OsString;
use ta_testkit::ReportWorld;

/// kid (%1) is a tracked agent with a parent; it is the caller.
fn world() -> ReportWorld {
    let mut w = ReportWorld {
        caller: "%1".into(),
        ..ReportWorld::default()
    };
    w.set("%1", "@agent", "kid");
    w.set("%1", "@tracked", "1");
    w
}

fn run(w: &mut ReportWorld, args: &[&str]) -> u8 {
    let os: Vec<OsString> = args.iter().map(OsString::from).collect();
    parse(w, &os, args).err().unwrap_or(0)
}

fn rejected(args: &[&str]) -> ReportWorld {
    let mut w = world();
    assert_ne!(run(&mut w, args), 0, "{args:?} accepted");
    w
}

#[test]
fn progress_reports_set_activity_and_print_it() {
    let mut w = world();
    assert_eq!(run(&mut w, &["--from", "kid", "resuming", "deployment"]), 0);
    assert_eq!(w.out, "reported: resuming deployment\n");
    assert!(w.calls().contains(&"target kid|".into()));
    let tail = &w.calls()[w.calls().len() - 2..];
    assert_eq!(tail, ["activity %1 resuming deployment", "progress %1"]);
    // Newlines and tabs fold to spaces, and the status keeps 60 characters.
    let mut w = world();
    let long = format!("a\nb\tc{}", "x".repeat(80));
    run(&mut w, &[&long]);
    let shown = w.panes["%1"].options["@activity"].clone();
    assert_eq!((shown.chars().count(), &shown[..5]), (60, "a b c"));
}

#[test]
fn help_goes_to_stdout_and_bad_usage_to_stderr() {
    let mut w = world();
    assert_eq!(run(&mut w, &["--help"]), 0);
    assert!(w.out.starts_with("usage: tmux-agent-report"));
    let mut w = world();
    assert_eq!(run(&mut w, &["--version", "--bogus"]), 0);
    assert_eq!(
        w.out,
        format!("tmux-agent-report {}\n", crate::version::text())
    );
    let w = rejected(&[]);
    assert!(w.err.starts_with("usage: tmux-agent-report"));
    assert!(w.calls().is_empty());
}

#[test]
fn needs_you_argument_errors_are_rejected() {
    for args in [
        &["--needs-you"][..],
        &["--needs-you", ""],
        &["--needs-you", "--waiting", "reason"],
        &["--local", "--needs-you", "reason"],
        &["--local-done", "--needs-you", "reason"],
    ] {
        let w = rejected(args);
        assert!(
            !w.calls().iter().any(|c| c.starts_with("needs_you")),
            "{args:?}"
        );
    }
}

#[test]
fn needs_you_requires_a_tracked_agent() {
    let mut w = world();
    assert_eq!(
        run(&mut w, &["--needs-you", "choose deployment\nregion"]),
        0
    );
    assert_eq!(w.out, "needs you: choose deployment region\n");
    assert_eq!(
        w.calls().last().unwrap(),
        "needs_you %1 choose deployment region"
    );
    let mut w = world();
    w.set("%1", "@tracked", "");
    assert_eq!(run(&mut w, &["--needs-you", "untracked question"]), 1);
    assert_eq!(
        w.err,
        "tmux-agent-report: --needs-you requires a tracked agent\n"
    );
    let mut w = world();
    w.set("%1", "@shell", "1");
    assert_eq!(run(&mut w, &["--needs-you", "from a shell"]), 1);
}

#[test]
fn mission_flags_need_a_progress_report() {
    let w = rejected(&["--mission", "", "x"]);
    assert_eq!(w.err, "tmux-agent-report: --mission needs an ID\n");
    for extra in [
        &["--pane", "%1", "--turn-end"][..],
        &["--save-work"],
        &["--local-done"],
    ] {
        let mut args = vec!["--mission", "M1"];
        args.extend_from_slice(extra);
        let w = rejected(&args);
        assert_eq!(
            w.err,
            "tmux-agent-report: --mission requires a progress report\n"
        );
    }
}

#[test]
fn reports_log_their_first_line_to_the_mission() {
    let mut w = world();
    w.missions.insert("M7".into());
    let text = format!("step\tone{}\nsecond line", "y".repeat(300));
    assert_eq!(run(&mut w, &["--mission", "M7", &text]), 0);
    let calls = w.calls();
    let log = calls.iter().find(|c| c.starts_with("log ")).unwrap();
    let line = log.strip_prefix("log kid M7 ").unwrap();
    assert_eq!((line.chars().count(), &line[..8]), (240, "step one"));
    // An explicit mission that cannot be logged fails the report.
    let mut w = world();
    assert_eq!(run(&mut w, &["--mission", "M8", "x"]), 1);
    assert!(!w.calls().iter().any(|c| c.starts_with("activity")));
}

#[test]
fn an_inherited_mission_only_warns() {
    let mut w = world();
    w.set("%1", "@mission", "M9");
    assert_eq!(run(&mut w, &["working"]), 0);
    assert!(w.calls().contains(&"log kid M9 working".into()));
    let warning = "warning: could not log inherited mission 'M9'; continuing report";
    assert!(w.err.contains(warning), "{}", w.err);
    assert_eq!(w.out, "reported: working\n");
    let mut w = world();
    run(&mut w, &["--needs-you", "question"]);
    assert!(!w.calls().iter().any(|c| c.starts_with("log ")));
}

#[test]
fn legacy_modes_still_report_progress() {
    for mode in ["--waiting", "--local"] {
        let mut w = world();
        assert_eq!(run(&mut w, &[mode, "still here"]), 0);
        assert!(w
            .err
            .contains(&format!("{mode} is deprecated; reporting progress")));
        assert_eq!(w.out, "reported: still here\n");
    }
    let mut w = world();
    assert_eq!(run(&mut w, &["--local-done"]), 0);
    assert_eq!(
        w.err,
        "tmux-agent-report: --local-done is no longer needed\n"
    );
    assert!(w.calls().is_empty());
    rejected(&["--local-done", "extra"]);
}

#[test]
fn shells_and_closed_panes_are_ignored() {
    let mut w = world();
    w.set("%1", "@shell", "1");
    assert_eq!(run(&mut w, &["--pane", "%1", "--turn-start"]), 0);
    assert!(!w
        .calls()
        .iter()
        .any(|c| c.starts_with("start") || c.starts_with("track")));
    let mut w = world();
    assert_eq!(run(&mut w, &["--pane", "%999", "--turn-end"]), 0);
    assert_eq!(w.calls().last().unwrap(), "target |%999");
}

#[test]
fn the_last_turn_or_tool_option_wins() {
    let mut w = world();
    run(&mut w, &["--pane", "%1", "--turn-end", "--turn-start"]);
    assert_eq!(w.calls().last().unwrap(), "start %1");
    let (mut end, mut start) = (world(), world());
    run(&mut end, &["--pane", "%1", "--tool-start", "--tool-end"]);
    run(&mut start, &["--pane", "%1", "--tool-end", "--tool-start"]);
    assert_ne!(end.calls(), start.calls());
}

#[test]
fn turn_hooks_track_the_pane_first() {
    let mut w = world();
    run(&mut w, &["--pane", "%1", "--turn-start"]);
    assert_eq!(
        w.calls(),
        [
            "ensure_ids",
            "migrate",
            "target |%1",
            "track %1",
            "start %1"
        ]
    );
    let mut w = world();
    run(&mut w, &["--pane", "%1", "--turn-end"]);
    assert_eq!(w.calls().last().unwrap(), "end %1   false");
    let mut w = world();
    run(&mut w, &["--pane", "%1", "--save-work"]);
    assert_eq!(w.calls().last().unwrap(), "save %1");
}

#[test]
fn tool_hooks_need_a_pane() {
    let mut w = world();
    assert_eq!(run(&mut w, &["--pane", "%1", "--tool-start"]), 0);
    assert_eq!(w.calls(), ["tool %1 Start"]);
    let w = rejected(&["--tool-end"]);
    assert!(w.calls().is_empty());
    rejected(&["--pane", "%1", "--asking", "--needs-you", "x"]);
}

#[test]
fn permission_overlays_follow_the_turn_plan() {
    let mut w = world();
    run(&mut w, &["--pane", "%1", "--perm", "on"]);
    assert_eq!(w.calls().last().unwrap(), "perm %1 true");
    // An open question keeps its attention instead of a permission overlay.
    let mut w = world();
    w.set("%1", "@asking", "1");
    run(&mut w, &["--pane", "%1", "--perm", "on"]);
    assert!(!w.calls().iter().any(|c| c.starts_with("perm")));
    // Clearing a permission resumes work only after a real overlay.
    let mut w = world();
    w.set("%1", "@perm_since", "17");
    w.set("%1", "@state", "needs_you");
    run(&mut w, &["--pane", "%1", "--perm", "off"]);
    assert_eq!(
        &w.calls()[w.calls().len() - 2..],
        ["perm %1 false", "working %1"]
    );
    let mut w = world();
    run(&mut w, &["--pane", "%1", "--perm", "off"]);
    assert_eq!(w.calls().last().unwrap(), "perm %1 false");
    // Permission hooks skip the turn-state migration.
    assert!(!w.calls().contains(&"migrate".into()));
}

#[test]
fn codex_notify_routes_through_its_thread() {
    let json = r#"{"type":"agent-turn-complete"}"#;
    let mut w = world();
    w.down = true;
    assert_eq!(run(&mut w, &["--codex-notify", json]), 0);
    assert!(w.calls().is_empty());
    let mut w = world();
    assert_eq!(
        run(&mut w, &["--agent-id", "a1", "--codex-notify", json]),
        0
    );
    assert_eq!(w.calls().last().unwrap(), &format!("notify {json} a1"));
    let mut w = world();
    w.notified = Some(("%1".into(), "rebound".into(), true));
    run(&mut w, &["--codex-notify", json]);
    assert_eq!(
        w.calls().last().unwrap(),
        &format!("end %1 {json} rebound true")
    );
    assert!(w.calls().contains(&"track %1".into()));
}

#[test]
fn codex_hook_only_drains_stdin() {
    let mut w = world();
    assert_eq!(run(&mut w, &["--codex-hook", "ignored"]), 0);
    assert_eq!(w.calls(), ["drain"]);
}
