//! Send routing over fakes, transcribed from ask-streamlined,
//! ask-message-file and notes: input sources, the recipient preflight,
//! replies, `--any`, closed-agent notes, missions and direct sends.

use super::post::Route;
use super::route::{route, Halt, Plan, Source};
use super::Req;
use crate::cmd::ask_parse::InputError;
use std::collections::BTreeMap;
use ta_testkit::{AskWorld, System};

const SENDER: &str = "a000000000001";
const RECEIVER: &str = "a000000000002";
const OTHER: &str = "a000000000003";
const CLOSED: &str = "a000000000009";

#[derive(Default)]
struct Input {
    files: BTreeMap<Vec<u8>, Vec<u8>>,
    piped: bool,
    tty: bool,
    stdin: Vec<u8>,
}
impl Source for Input {
    fn file(&self, path: &[u8]) -> Result<Vec<u8>, InputError> {
        self.files.get(path).cloned().ok_or(InputError {
            text: "cannot read message file".into(),
            prefixed: true,
            status: 1,
        })
    }
    fn piped(&self) -> bool {
        self.piped
    }
    fn tty(&self) -> bool {
        self.tty
    }
    fn stdin(&self, _: &str) -> Result<Vec<u8>, InputError> {
        Ok(self.stdin.clone())
    }
}

/// sender %0, receiver %1 and other %2, all connected.
fn world() -> AskWorld {
    let mut w = AskWorld {
        caller: "%0".into(),
        trusted: true,
        ..AskWorld::default()
    };
    w.agent("%0", "sender", SENDER);
    w.agent("%1", "receiver", RECEIVER);
    w.agent("%2", "other", OTHER);
    w.connect("%0", "%1");
    w.connect("%0", "%2");
    w.connect("%1", "%2");
    w
}

fn ask(target: &str, body: &str) -> Req {
    Req {
        target: target.into(),
        kind: "request".into(),
        positional: !body.is_empty(),
        msg: body.into(),
        ..Req::default()
    }
}

fn note(target: &str, body: &str) -> Req {
    Req {
        kind: "note".into(),
        ..ask(target, body)
    }
}

struct Run {
    world: AskWorld,
    env: System,
    input: Input,
}
impl Run {
    fn new() -> Self {
        Self {
            world: world(),
            env: System::default(),
            input: Input::default(),
        }
    }
    fn var(mut self, k: &str, v: &str) -> Self {
        self.env.vars.insert(k.into(), v.into());
        self
    }
    fn route(&mut self, req: &mut Req) -> Result<Plan, Halt> {
        route(req, &mut self.world, &self.env, &self.input)
    }
    fn post(&mut self, mut req: Req) -> Route {
        match self.route(&mut req) {
            Ok(Plan::Post(r)) => r,
            other => panic!("not a post: {other:?}"),
        }
    }
    fn error(&mut self, mut req: Req) -> String {
        match self.route(&mut req) {
            Err(halt) => halt.text,
            Ok(plan) => panic!("unexpected success: {plan:?}"),
        }
    }
}

fn has(text: &str, part: &str) {
    assert!(text.contains(part), "{part:?} not in {text:?}");
}

#[test]
fn bodies_in_the_recipient_slot_are_missing_recipients() {
    // An empty recipient variable leaves one body argument, read from stdin.
    let long = "x".repeat(300);
    for body in ["line one\nline two", &long, "unknown-recipient", "%999999"] {
        let mut run = Run::new();
        run.input.stdin = b"body".to_vec();
        has(&run.error(ask(body, "")), "tmux-ask: missing recipient");
    }
}

#[test]
fn positional_text_conflicts_with_piped_stdin() {
    let mut run = Run::new();
    let route = run.post(ask("receiver", "positional with idle stdin"));
    assert_eq!(
        (route.peer.as_str(), route.to_id.as_str()),
        ("%1", RECEIVER)
    );
    run.input.piped = true;
    has(&run.error(ask("receiver", "conflict")), "stdin conflicts");
}

#[test]
fn a_terminal_or_empty_stdin_has_no_message() {
    let mut run = Run::new();
    run.input.tty = true;
    has(
        &run.error(ask("receiver", "")),
        "no message (pass it as arguments or on stdin)",
    );
    run.input.tty = false;
    has(&run.error(ask("receiver", "")), "tmux-ask: empty message");
    run.input.stdin = b"from stdin".to_vec();
    let mut req = ask("receiver", "");
    assert!(matches!(run.route(&mut req), Ok(Plan::Post(_))));
    assert_eq!(req.msg, b"from stdin");
}

#[test]
fn a_lone_reply_argument_explains_both_forms() {
    let mut req = ask("one positional body", "");
    req.reply = true;
    let text = Run::new().error(req);
    has(&text, r#"--reply -- "text" or --reply NAME "text""#);
}

#[test]
fn message_files_must_not_be_empty() {
    let mut run = Run::new();
    run.input.files.insert(b"empty".to_vec(), Vec::new());
    run.input
        .files
        .insert(b"body".to_vec(), b"file body".to_vec());
    let mut req = ask("receiver", "");
    req.file_given = true;
    req.file = b"empty".to_vec();
    has(&run.error(req), "tmux-ask: empty message");
    let mut req = ask("receiver", "");
    (req.file_given, req.file) = (true, b"body".to_vec());
    assert!(run.route(&mut req).is_ok());
    assert_eq!(
        (req.msg.as_slice(), req.full.as_slice()),
        (&b"file body"[..], &b"file body"[..])
    );
    // A summary keeps its short text and retains the file as the full body.
    let mut req = ask("receiver", "short");
    (req.file_given, req.file) = (true, b"body".to_vec());
    assert!(run.route(&mut req).is_ok());
    assert_eq!(
        (req.msg.as_slice(), req.full.as_slice()),
        (&b"short"[..], &b"file body"[..])
    );
}

fn reply(body: &str) -> Req {
    let mut req = ask("", body);
    (req.kind, req.reply) = ("reply".into(), true);
    req
}

#[test]
fn nameless_replies_go_to_the_latest_requester() {
    let mut run = Run::new();
    run.world.caller = "%1".into();
    has(
        &run.error(reply("no requester")),
        "no remembered requester; use --reply NAME",
    );
    run.world.set("%1", "@last_requester", OTHER);
    let route = run.post(reply("nameless positional reply"));
    assert_eq!(
        (route.peer.as_str(), route.to_name.as_str()),
        ("%2", "other")
    );
    // Renaming the requester keeps stable identity routing.
    run.world.set("%2", "@agent", "renamed");
    assert_eq!(run.post(reply("after rename")).to_name, "renamed");
    run.world.panes.remove("%2");
    has(
        &run.error(reply("closed requester")),
        "latest requester is unavailable",
    );
}

#[test]
fn replies_need_a_connection_unless_any() {
    let mut run = Run::new();
    run.world.caller = "%1".into();
    run.world.set("%1", "@last_requester", SENDER);
    run.world.panes.get_mut("%1").unwrap().peers = vec!["%2".into()];
    has(&run.error(reply("not connected")), "not connected");
    let mut req = reply("authorized unrelated reply");
    req.any = true;
    assert_eq!(run.post(req).to_name, "sender");
}

#[test]
fn any_refuses_self_shells_and_nameless_panes() {
    let mut run = Run::new();
    let any = |target: &str| Req {
        any: true,
        ..note(target, "body")
    };
    has(&run.error(any("sender")), "tmux-ask: that's you");
    run.world.panes.get_mut("%2").unwrap().shell = true;
    has(&run.error(any("other")), "%2 is a shell pane");
    // Named shells are refused before peer filtering hides them.
    has(&run.error(ask("other", "body")), "%2 is a shell pane");
    run.world.panes.get_mut("%2").unwrap().shell = false;
    run.world.set("%2", "@agent", "");
    has(
        &run.error(any("%2")),
        "pane %2 has no name, so it couldn't reply",
    );
}

/// receiver closed with sender as parent; outsider closed and unrelated.
fn closed_run() -> Run {
    let mut run = Run::new();
    run.world.panes.remove("%1");
    run.world.panes.remove("%2");
    run.world.closed_record(RECEIVER, "receiver", SENDER);
    run.world.closed_record(OTHER, "outsider", "");
    run
}

#[test]
fn notes_reach_closed_agents_they_own_or_knew() {
    let mut run = closed_run();
    let route = run.post(note("receiver", "arrived while closed"));
    assert_eq!((route.peer.as_str(), route.to_id.as_str()), ("", RECEIVER));
    assert_eq!(route.to_name, "receiver");
    has(
        &run.error(note("outsider", "forbidden")),
        "'outsider' is not connected; use --any",
    );
    let any = Req {
        any: true,
        ..note("outsider", "closed any")
    };
    assert_eq!(run.post(any).to_id, OTHER);
    run.world.closed.insert("%0".into(), OTHER.into());
    assert_eq!(run.post(note("outsider", "historical peer")).to_id, OTHER);
}

#[test]
fn closed_names_must_be_unique_known_and_closed() {
    let mut run = closed_run();
    run.world.closed_record(CLOSED, "receiver", "");
    has(
        &run.error(note("receiver", "ambiguous")),
        "ambiguous closed agent 'receiver'; use its agent ID",
    );
    assert_eq!(
        run.post(note(RECEIVER, "closed by exact ID")).to_id,
        RECEIVER
    );
    run.world.records.clear();
    has(&run.error(note("ghost", "x")), "no agent named 'ghost'");
    run.world.closed_record(SENDER, "me", "");
    has(&run.error(note("me", "x")), "no live pane or closed record");
    run.world.panes.remove("%0");
    run.world.agent("%0", "", SENDER);
    run.world.records.get_mut(SENDER).unwrap().remove("closed");
    run.world
        .records
        .insert(OTHER.into(), [("name".into(), "old".into())].into());
    has(
        &run.error(note("old", "x")),
        "agent 'old' has no live pane or closed record",
    );
}

#[test]
fn a_closed_note_to_your_own_id_finds_your_live_pane_first() {
    let mut run = closed_run();
    run.world.closed_record(CLOSED, "twin", "");
    run.world.set("%0", "@agent_id", CLOSED);
    has(
        &run.error(note("twin", "x")),
        "agent 'twin' has no live pane or closed record",
    );
}

#[test]
fn missions_must_be_readable_before_anything_is_saved() {
    let mut run = Run::new();
    let mut req = ask("receiver", "request work");
    req.mission = "M3".into();
    has(
        &run.error(req),
        "cannot read mission 'M3'; message was not saved",
    );
    run.world.missions.insert("M3".into(), "record".into());
    let mut req = ask("receiver", "request work");
    req.mission = "M3".into();
    assert!(run.route(&mut req).is_ok());
    assert_eq!(req.record, "record");
    has(&run.world.calls.borrow().join("\n"), "mission tmux-ask M3");
}

#[test]
fn membership_supplies_the_mission_unless_skipped() {
    let mut run = Run::new();
    run.world.set("%0", "@mission", "M9");
    has(&run.error(ask("receiver", "x")), "cannot read mission 'M9'");
    let mut run = Run::new().var("TMUX_ASK_SKIP_AUTO_LOG", "1");
    run.world.set("%0", "@mission", "M9");
    let mut req = ask("receiver", "x");
    assert!(run.route(&mut req).is_ok());
    assert_eq!(req.mission, "");
    run.world.missions.insert("M9".into(), String::new());
    let mut run2 = Run::new();
    run2.world = std::mem::take(&mut run.world);
    let mut req = ask("receiver", "x");
    assert!(run2.route(&mut req).is_ok());
    assert_eq!(req.mission, "M9");
}

#[test]
fn nameless_senders_are_named_only_when_trusted() {
    let mut run = Run::new();
    run.world.set("%0", "@agent", "");
    let route = run.post(note("receiver", "x"));
    assert_eq!(route.me, "auto");
    let calls = run.world.calls.borrow().clone();
    assert_eq!(
        calls,
        [
            "ensure_ids",
            "auto_name %0",
            "lock %0 import=false",
            "snapshot"
        ]
    );
    let mut run = Run::new();
    run.world.set("%0", "@agent", "");
    run.world.trusted = false;
    has(
        &run.error(ask("receiver", "x")),
        "this pane has no name; run tmux-connect first",
    );
}

#[test]
fn a_held_identity_lock_is_not_taken_again() {
    let mut run = Run::new();
    run.post(ask("receiver", "x"));
    has(&run.world.calls.borrow().join("\n"), "lock %0 import=true");
    let mut run = Run::new().var("TMUX_ASK_IDENTITY_LOCKED", "1");
    run.post(ask("receiver", "x"));
    assert_eq!(*run.world.calls.borrow(), ["snapshot"]);
}

#[test]
fn wrappers_and_outside_agents_send_directly() {
    let mut run = Run::new().var("TMUX_AGENTS_SOCK", "/s");
    let mut req = ask("anyone", "x");
    req.from = "wrapped".into();
    match run.route(&mut req) {
        Ok(Plan::Direct { from, pane: None }) => assert_eq!(from, "wrapped"),
        other => panic!("{other:?}"),
    }
    let mut req = ask("anyone", "x");
    req.summary = b"short".to_vec();
    has(
        &run.error(req),
        "direct delivery does not support --summary or --mission",
    );
    has(&run.error(reply("x")), "tmux-ask: use --reply NAME");
    let mut run = Run::new().var("TMUX", "/t,1,0");
    run.world.direct.insert("outside".into());
    match run.route(&mut ask("outside", "x")) {
        Ok(Plan::Direct { from, pane }) => {
            assert_eq!((from, pane), ("sender".into(), Some("%0".into())))
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn outside_agents_pass_the_recipient_preflight() {
    let mut run = Run::new().var("TMUX_AGENTS_NAME", "me");
    run.input.stdin = b"x".to_vec();
    assert!(matches!(
        run.route(&mut ask("nobody-known", "")),
        Ok(Plan::Direct { .. })
    ));
    let mut run = Run::new();
    run.input.stdin = b"x".to_vec();
    run.world.direct.insert("outside".into());
    run.world.closed_record(CLOSED, "gone", "");
    for name in ["outside", "gone"] {
        // The preflight passes; the later steps choose the route.
        let text = match run.route(&mut ask(name, "")) {
            Err(h) => h.text,
            Ok(_) => String::new(),
        };
        assert!(!text.contains("missing recipient"), "{name}: {text}");
    }
}
