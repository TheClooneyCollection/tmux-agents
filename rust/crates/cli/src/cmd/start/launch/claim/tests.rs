//! Taking over the current pane over a fake, transcribed from
//! start-takeover and pane-pins: named panes need their own terminal,
//! wrapper pins rotate only when safe, and chain panes claim atomically.

use super::take::{locate, take, Stop};
use super::{expand, prefix};
use std::ffi::OsStr;
use ta_testkit::{claim_world, ClaimState, ClaimWorld};
use ta_tmux::ports::Host;

const PIN: &str = "a000000000007";
const NEW: &str = "a000000000008";
const FRESH: &str = "run start from a fresh pane";

fn died(r: Result<impl Sized, Stop>) -> String {
    match r {
        Err(Stop::Die(text)) => text,
        Err(other) => panic!("not a message: {other:?}"),
        Ok(_) => panic!("accepted"),
    }
}

fn named(name: &str) -> ClaimWorld {
    let mut w = claim_world();
    w.set("%1", "@agent", name);
    w
}

/// A world whose takeover state is X.
fn with(x: ClaimState) -> ClaimWorld {
    ClaimWorld { x, ..claim_world() }
}

/// A Codex wrapper's idle pane: pinned, unnamed, its own terminal.
fn wrapped() -> ClaimWorld {
    let mut w = claim_world();
    w.set("%1", "@agent_id", PIN);
    w.set("%1", "@codex_wrapper_id", PIN);
    w.owners.insert(PIN.into(), "%1".into());
    w
}

#[test]
fn a_named_pane_is_taken_only_from_its_own_terminal() {
    let mut w = named("stale-label");
    let found = locate(&mut w).unwrap();
    assert_eq!(
        (found.pane.as_str(), found.existing.to_str()),
        ("%1", Some("stale-label"))
    );
    assert!(found.wrapper_id.is_empty());
    for stdin in [None, Some("/dev/ttys009")] {
        let mut w = named("stale-label");
        w.stdin = stdin.map(str::to_owned);
        let text = died(locate(&mut w));
        assert!(
            text.starts_with("pane 'stale-label' is already named"),
            "{text}"
        );
        assert!(text.contains("not running from its own terminal"), "{text}");
        assert!(
            text.contains("quit the agent") && text.contains("fresh pane"),
            "{text}"
        );
        assert!(w.calls().is_empty(), "{:?}", w.calls());
    }
    // A pane without a tty is never its own terminal.
    let mut w = named("x");
    w.set("%1", "#{pane_tty}", "");
    assert!(died(locate(&mut w)).contains("own terminal"));
}

#[test]
fn an_unnamed_pane_without_a_pin_is_free() {
    let mut w = with(ClaimState {
        stdin: None,
        ..ClaimState::default()
    });
    let found = locate(&mut w).unwrap();
    assert!(found.existing.is_empty() && found.wrapper_id.is_empty());
}

#[test]
fn a_wrapper_pin_is_claimed_only_from_its_own_idle_terminal() {
    let found = locate(&mut wrapped()).unwrap();
    assert_eq!(found.wrapper_id, PIN);
    let refuse = |change: &dyn Fn(&mut ClaimWorld)| {
        let mut w = wrapped();
        change(&mut w);
        let text = died(locate(&mut w));
        assert_eq!(
            text,
            format!("cannot claim agent identity for pane %1; {FRESH}")
        );
    };
    refuse(&|w| w.stdin = Some("/dev/ttys002".into()));
    refuse(&|w| w.stdin = None);
    refuse(&|w| w.set("%1", "@codex_wrapper_id", "a000000000009"));
    refuse(&|w| w.set("%1", "@agent_id", "not-an-id"));
    refuse(&|w| w.detect = 0);
    refuse(&|w| w.detect = 2);
    for key in ["CODEX_THREAD_ID", "CLAUDECODE", "TMUX_AGENTS_ID"] {
        refuse(&|w| drop(w.vars.insert(key.into(), "1".into())));
    }
    let mut w = wrapped();
    w.vars.insert("CLAUDECODE".into(), String::new());
    locate(&mut w).unwrap();
}

#[test]
fn a_lone_unrecorded_pin_rotates_to_the_new_identity() {
    let mut w = wrapped();
    take(&mut w, "%1", OsStr::new(NEW), OsStr::new(PIN), None).unwrap();
    assert_eq!(w.agent_id("%1"), NEW);
    assert!(!w.panes["%1"].options.contains_key("@codex_wrapper_id"));
    let guard = format!("#{{==:#{{@agent_id}}:#{{@codex_wrapper_id}}:#{{@agent}}#{{@tracked}}#{{@shell}}#{{@launch_hooks}}#{{@parent}}#{{@role}}#{{@state}},{PIN}:{PIN}:}}");
    assert_eq!(
        w.calls(),
        [format!("if-shell {guard}"), format!("claim {NEW}")]
    );
}

#[test]
fn a_shared_recorded_or_changed_pin_is_not_rotated() {
    let refused = |w: &mut ClaimWorld| {
        let text = died(take(w, "%1", OsStr::new(NEW), OsStr::new(PIN), None));
        assert_eq!(
            text,
            format!("cannot claim agent identity for pane %1; {FRESH}")
        );
        assert_eq!(w.agent_id("%1"), PIN);
        assert!(!w.calls().iter().any(|c| c.starts_with("claim")));
    };
    let mut w = wrapped();
    w.owners.insert(PIN.into(), "%1\n%4".into());
    refused(&mut w);
    assert!(w.calls().is_empty());
    let mut w = wrapped();
    w.field(PIN, "name", "");
    refused(&mut w);
    // The pane changed between the check and the guard.
    let mut w = wrapped();
    w.guard_holds = false;
    refused(&mut w);
    assert_eq!(w.calls().len(), 1);
}

#[test]
fn a_chain_pane_claims_in_one_guarded_step() {
    let mut w = claim_world();
    take(
        &mut w,
        "%1",
        OsStr::new(NEW),
        OsStr::new(""),
        Some("#{@agent}"),
    )
    .unwrap();
    let calls = [
        "if-shell #{==:#{@agent},}",
        "ensure_ids",
        "migrate",
        &format!("claim {NEW}"),
    ];
    assert_eq!(w.calls(), calls);
    let mut w = with(ClaimState {
        guard_holds: false,
        ..ClaimState::default()
    });
    let text = died(take(
        &mut w,
        "%1",
        OsStr::new(NEW),
        OsStr::new(""),
        Some("x"),
    ));
    assert_eq!(
        text,
        "pane was claimed during chain startup; use --new-window"
    );
    assert_eq!(w.calls().len(), 1, "no migration after a lost race");
}

#[test]
fn a_failed_identity_claim_refuses_the_pane() {
    let mut w = with(ClaimState {
        claimable: false,
        ..ClaimState::default()
    });
    let text = died(take(&mut w, "%1", OsStr::new(NEW), OsStr::new(""), None));
    assert!(text.ends_with(FRESH));
    assert_eq!(w.calls(), [format!("claim {NEW}")]);
}

#[test]
fn templates_expand_every_name_placeholder() {
    assert_eq!(
        expand(b"--name={name}/{name}", b"m"),
        Some(b"--name=m/m".to_vec())
    );
    assert_eq!(expand(b"--model", b"m"), None);
}

#[test]
fn profiles_name_themselves_codex() {
    let homes = OsStr::new("extra=/tmp/profile");
    assert_eq!(prefix(OsStr::new("extra"), homes), "codex");
    assert_eq!(prefix(OsStr::new("claude"), homes), "claude");
    assert_eq!(prefix(OsStr::new("aider"), homes), "aider");
}
