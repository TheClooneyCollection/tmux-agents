//! `tmux-agents mission` over a fake world.
use super::*;

#[test]
fn delivery_reports_launch_error() {
    let mut stderr = Vec::new();
    assert!(!deliver(
        &AtomicI32::new(0),
        "tmux-ask",
        || Err(io::Error::new(io::ErrorKind::NotFound, "missing helper")),
        &mut stderr
    )
    .unwrap());
    assert_eq!(stderr, b"tmux-agents-mission: tmux-ask: missing helper\n");
}
#[test]
fn signal_waits_for_dispatch() {
    let flag = AtomicI32::new(0);
    for sig in [libc::SIGINT, libc::SIGTERM] {
        let mut completed = false;
        let result = deliver(
            &flag,
            "stub",
            || {
                flag.store(sig, Ordering::SeqCst);
                completed = true;
                Ok(true)
            },
            io::sink(),
        );
        assert!(completed);
        assert!(matches!(result,Err(Error::Exit(code)) if code==128+sig as u8));
    }
}

// ---- the commands over a fake world, transcribed from mission.sh,
// mission-from-inferred and mission-tasks ----

use super::execute::execute;
use std::fs;
use ta_testkit::MissionWorld;

struct Run {
    _tmp: tempfile::TempDir,
    w: MissionWorld,
}

impl Run {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let w = MissionWorld::new(&tmp.path().join("missions/project"));
        Self { _tmp: tmp, w }
    }
    fn go(&mut self, words: &[&str]) -> Result<()> {
        let words: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        execute(&mut self.w, &words)
    }
    /// Run and return stdout.
    fn ok(&mut self, words: &[&str]) -> String {
        if let Err(e) = self.go(words) {
            panic!("{words:?} failed: {e:?}");
        }
        self.w.take()
    }
    fn message(&mut self, words: &[&str]) -> String {
        match self.go(words) {
            Err(Error::Message(text)) => text,
            other => panic!("{words:?}: {other:?}"),
        }
    }
    fn file(&self, name: &str) -> String {
        fs::read_to_string(self.w.dir.join(name)).unwrap_or_default()
    }
    fn has(&self, name: &str, line: &str) -> bool {
        self.file(name).lines().any(|l| l == line)
    }
}

#[test]
fn add_allocates_ids_and_records_the_author() {
    let mut r = Run::new();
    assert_eq!(r.ok(&["add", "Build mission"]), "M1\n");
    assert!(r.has("M1.mission", "owner=tester") && r.has("M1.mission", "status=design"));
    assert!(r.has("M1.mission", "created=100") && r.has("M1.mission", "updated=100"));
    let out = r.ok(&[
        "add", "Other", "--goal", "Ship it", "--owner", "alice", "--from", "x",
    ]);
    assert_eq!(out, "M2\n");
    assert!(r.has("M2.mission", "goal=Ship it") && r.has("M2.mission", "owner=alice"));
}

#[test]
fn the_author_is_the_calling_pane_unless_from_names_one() {
    let mut r = Run::new();
    r.w.caller = Ok("trusted-worker".into());
    r.ok(&["add", "Trusted"]);
    assert!(r.has("M1.mission", "owner=trusted-worker"));
    r.w.caller = Err("this pane has no name; pass --from ME".into());
    assert_eq!(
        r.message(&["add", "Refused"]),
        "this pane has no name; pass --from ME"
    );
    assert!(!r.w.dir.join("M2.mission").exists());
    r.ok(&["add", "Explicit", "--from", "named"]);
    assert!(r.has("M2.mission", "owner=named"));
}

#[test]
fn set_logs_status_transitions_once() {
    let mut r = Run::new();
    r.ok(&["add", "M"]);
    r.w.now = "200".into();
    assert_eq!(
        r.ok(&["set", "M1", "--status", "plan-ready", "--title", "T=x\\y"]),
        ""
    );
    assert!(r.has("M1.mission", "updated=200") && r.has("M1.mission", "created=100"));
    assert!(r.has("M1.mission", "title=T=x\\y"));
    assert_eq!(
        r.file("M1.log"),
        "200\ttester\tstatus\tstatus: design -> plan-ready\n"
    );
    r.ok(&["set", "M1", "--status", "plan-ready"]);
    assert_eq!(r.file("M1.log").lines().count(), 1, "same status, no entry");
}

#[test]
fn a_decision_resumes_only_a_waiting_mission() {
    let mut r = Run::new();
    r.ok(&["add", "M", "--status", "needs-decision"]);
    r.w.now = "400".into();
    let out = r.ok(&["log", "M1", "Use the layout", "--kind", "decision"]);
    assert_eq!(out, "M1 status: needs-decision -> active\n");
    assert!(r.has("M1.mission", "status=active"));
    assert!(r.has("M1.log", "400\ttester\tdecision\tUse the layout"));
    assert!(r.has(
        "M1.log",
        "400\ttester\tstatus\tstatus: needs-decision -> active"
    ));
    let before = r.file("M1.log").lines().count();
    assert_eq!(r.ok(&["log", "M1", "Keep", "--kind", "decision"]), "");
    assert!(r.has("M1.mission", "status=active"));
    assert_eq!(r.file("M1.log").lines().count(), before + 1);
    r.ok(&["set", "M1", "--status", "needs-decision"]);
    assert_eq!(
        r.ok(&["log", "M1", "Still waiting", "--kind", "handoff"]),
        ""
    );
    assert!(r.has("M1.mission", "status=needs-decision"));
    r.ok(&["log", "M1", "progress text"]);
    assert!(r
        .file("M1.log")
        .ends_with("\ttester\tprogress\tprogress text\n"));
}

#[test]
fn done_completes_and_notifies_the_named_peer() {
    let mut r = Run::new();
    r.ok(&["add", "M"]);
    r.ok(&["done", "M1", "Shipped", "--notify", "main"]);
    assert!(r.has("M1.mission", "status=done"));
    assert!(r.file("M1.log").ends_with("\ttester\tdone\tShipped\n"));
    assert_eq!(r.w.notified, ["tester --note main M1 done: Shipped"]);
    r.ok(&["add", "N"]);
    r.ok(&[
        "set", "M2", "--status", "active", "--notify", "main", "--notice",
    ]);
    assert_eq!(
        r.w.notified[1],
        "tester --notice main M2 status: design -> active"
    );
    // No status change, no notification.
    r.ok(&["set", "M2", "--status", "active", "--notify", "main"]);
    assert_eq!(r.w.notified.len(), 2);
}

#[test]
fn a_failed_notification_keeps_the_saved_change() {
    let mut r = Run::new();
    r.ok(&["add", "M"]);
    r.w.notify_ok = false;
    let text = r.message(&["done", "M1", "x", "--notify", "main"]);
    let expected = "mission saved, but notification to 'main' failed; retry the notification only";
    assert_eq!(text, expected);
    assert!(r.has("M1.mission", "status=done"));
}

#[test]
fn a_signal_under_the_lock_saves_nothing() {
    let mut r = Run::new();
    r.w.flag.store(libc::SIGTERM, Ordering::SeqCst);
    assert!(
        matches!(r.go(&["add", "M"]), Err(Error::Exit(code)) if code == 128 + libc::SIGTERM as u8)
    );
    assert!(!r.w.dir.join("M1.mission").exists() && r.w.out.is_empty());
    assert!(!r.w.dir.join(".lock").exists(), "the lock is released");
    r.ok(&["add", "M"]);
    r.w.flag.store(libc::SIGINT, Ordering::SeqCst);
    let res = r.go(&["done", "M1", "x", "--notify", "main"]);
    assert!(matches!(res, Err(Error::Exit(130))), "{res:?}");
    assert!(r.w.notified.is_empty());
}

#[test]
fn show_and_list_read_the_records() {
    let mut r = Run::new();
    r.ok(&["add", "First"]);
    r.ok(&["add", "Second"]);
    for text in ["a", "b", "c"] {
        r.ok(&["log", "M1", text]);
    }
    r.w.limit = "7".into();
    let show = r.ok(&["show", "M1", "--log", "1"]);
    assert!(show.contains("\tc\n") && !show.contains("\tb\n"), "{show}");
    assert!(show.contains("\nhelpers 0/7\n"), "{show}");
    assert_eq!(r.ok(&["show", "M1", "--log", "0"]).matches('\t').count(), 0);
    r.ok(&["set", "M2", "--status", "done"]);
    assert_eq!(r.ok(&["list"]).lines().count(), 1, "done is hidden");
    assert_eq!(r.ok(&["list", "--all"]).lines().count(), 2);
    let tsv = r.ok(&["list", "--all", "--tsv"]);
    let ids: Vec<_> = tsv.lines().map(|l| l.split('\t').next().unwrap()).collect();
    assert_eq!(ids, ["M1", "M2"]);
}

#[test]
fn bad_input_is_refused() {
    let mut r = Run::new();
    r.ok(&["add", "M"]);
    assert_eq!(r.message(&["show", "M99"]), "unknown mission ID");
    assert_eq!(
        r.message(&["set", "../M1", "--title", "x"]),
        "unknown mission ID"
    );
    for words in [
        &["set", "M1", "--status", "nope"][..],
        &["log", "M1", "t", "--kind", "nope"],
    ] {
        assert!(r.go(words).is_err(), "{words:?}");
    }
    let res = r.go(&["add", "bad\ttitle"]);
    assert!(matches!(res, Err(Error::Invalid(..))), "{res:?}");
    fs::create_dir(r.w.dir.join(".lock")).unwrap();
    let text = r.message(&["log", "M1", "Locked"]);
    assert!(text.contains("locked after retries"), "{text}");
    assert!(r.w.dir.join(".lock").is_dir(), "a foreign lock stays");
}

#[test]
fn send_hands_the_text_and_author_to_dispatch() {
    let mut r = Run::new();
    r.ok(&["add", "M"]);
    r.ok(&["send", "M1", "Implement the plan"]);
    r.w.stdin = Some("From stdin\n".into());
    r.ok(&["send", "M1"]);
    assert_eq!(
        r.w.sent,
        ["M1 tester Implement the plan", "M1 tester From stdin\n"]
    );
}

#[test]
fn tasks_are_added_and_claimed_by_live_agents() {
    let mut r = Run::new();
    r.ok(&["add", "Tasks"]);
    assert_eq!(
        r.ok(&["task", "add", "M1", "Blocked", "--needs", "T2"]),
        "T1\n"
    );
    assert_eq!(
        r.ok(&["task", "add", "M1", "Ready", "--doc", "file"]),
        "T2\n"
    );
    let refused = r.message(&["task", "claim", "M1", "T2", "--from", "unknown"]);
    assert!(refused.contains("no live registration"), "{refused}");
    r.w.live.insert("alice".into(), "a000000000001".into());
    let blocked = r.message(&["task", "claim", "M1", "T1", "--from", "alice"]);
    assert!(blocked.contains("T2"), "{blocked}");
    assert_eq!(
        r.ok(&["task", "claim", "M1", "--next", "--from", "alice"]),
        "T2\tfile\tReady\n"
    );
    assert!(r
        .file("M1.log")
        .contains("\talice\tprogress\ttask T2 claimed by alice\n"));
    let list = r.ok(&["task", "list", "M1", "--from", "alice"]);
    assert!(list.contains("T2") && list.contains("alice"), "{list}");
}
