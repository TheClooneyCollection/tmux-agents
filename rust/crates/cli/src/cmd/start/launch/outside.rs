//! Lines 241 to 301 outside tmux: the caller's environment for the child,
//! and the plain launch reparsed in a project session.
use super::shell::{assign, Ctx, Res, PROGRAM};
use super::window::{self, Place, Window};
use std::ffi::OsString;

const DROPPED: [&str; 5] = [
    "CLAUDECODE",
    "TMUX_AGENTS_ID",
    "TMUX_AGENTS_PINNED",
    "TMUX_AGENTS_DEPTH",
    "TMUX_AGENTS_KIND",
];

/// `env -u ... CALLER_ENV`: the launch environment from before any change.
pub fn caller_env(cx: &Ctx, snapshot: &[(String, Option<OsString>)]) -> Vec<OsString> {
    let mut argv: Vec<OsString> = vec!["env".into()];
    for key in DROPPED {
        argv.extend(["-u".into(), key.into()]);
    }
    argv.push(assign(
        "CLAUDE_CONFIG_DIR",
        &cx.or_home("CLAUDE_CONFIG_DIR", "/.claude"),
    ));
    argv.push(assign("HOME", &cx.var("HOME").unwrap_or_default()));
    argv.push(assign(
        "XDG_STATE_HOME",
        &cx.or_home("XDG_STATE_HOME", "/.local/state"),
    ));
    for (key, value) in snapshot {
        if let (false, Some(value)) = (DROPPED.contains(&key.as_str()), value) {
            argv.push(assign(key, value));
        }
    }
    argv
}

/// Line 243: reparse the original invocation in its pane.
pub fn launch(
    cx: &Ctx,
    args: &[OsString],
    snapshot: &[(String, Option<OsString>)],
    inner: super::inner::Inner,
) -> Res<()> {
    window::open(cx, plan(cx, args, snapshot, inner))
}

fn plan<'a>(
    cx: &Ctx,
    args: &[OsString],
    snapshot: &'a [(String, Option<OsString>)],
    inner: super::inner::Inner,
) -> Window<'a> {
    let mut argv: Vec<OsString> = vec!["env".into()];
    argv.push(assign("TMUX_START_CODEX_HOMES", &cx.codex_homes));
    argv.push(cx.here.join(PROGRAM).into_os_string());
    argv.extend(args.iter().cloned());
    Window {
        argv,
        name: OsString::new(),
        place: Place::Outside,
        attempt: inner.attempt_id,
        status: inner.status,
        snapshot,
    }
}

#[test]
fn outside_window_retains_cleanup_identity() {
    let cx = Ctx::new(OsString::new(), false);
    let inner = super::inner::Inner {
        attempt_id: "a123456789abc".into(),
        status: "/tmp/status".into(),
        ..Default::default()
    };
    let w = plan(&cx, &[], &[], inner);
    assert_eq!(w.attempt, "a123456789abc");
    assert_eq!(w.status, "/tmp/status");
}
