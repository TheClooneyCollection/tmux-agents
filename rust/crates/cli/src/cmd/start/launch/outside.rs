//! Lines 260 to 363 without a chain: outside tmux, start the same launch in
//! a project session and attach to it.
use super::shell::{argv, base, die, is_tty, Ctx, Res, PROGRAM};
use std::{
    env,
    ffi::{OsStr, OsString},
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        process::CommandExt,
    },
};

const DROPPED: [&str; 5] = [
    "CLAUDECODE",
    "TMUX_AGENTS_ID",
    "TMUX_AGENTS_PINNED",
    "TMUX_AGENTS_DEPTH",
    "TMUX_AGENTS_KIND",
];

/// `${session//./_}` and `${session//:/_}` of the directory's basename.
fn session_name(dir: &OsStr) -> OsString {
    let name = base(dir).as_bytes();
    let name = if name.is_empty() { b"root" } else { name };
    let name: Vec<u8> = name
        .iter()
        .map(|&b| if b == b'.' || b == b':' { b'_' } else { b })
        .collect();
    OsStr::from_bytes(&name).to_owned()
}

fn or_default(key: &str, fallback: &str) -> OsString {
    env::var_os(key)
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            let mut home = env::var_os("HOME").unwrap_or_default();
            home.push(fallback);
            home
        })
}

/// The child argv: `env -u ... CALLER_ENV env TMUX_START_CODEX_HOMES=... start ARGS`.
fn child_argv(
    cx: &Ctx,
    args: &[OsString],
    snapshot: &[(String, Option<OsString>)],
) -> Vec<OsString> {
    let mut argv: Vec<OsString> = vec!["env".into()];
    for key in DROPPED {
        argv.extend(["-u".into(), key.into()]);
    }
    let assign = |key: &str, value: &OsStr| {
        let mut pair = OsString::from(format!("{key}="));
        pair.push(value);
        pair
    };
    argv.push(assign(
        "CLAUDE_CONFIG_DIR",
        &or_default("CLAUDE_CONFIG_DIR", "/.claude"),
    ));
    argv.push(assign("HOME", &env::var_os("HOME").unwrap_or_default()));
    argv.push(assign(
        "XDG_STATE_HOME",
        &or_default("XDG_STATE_HOME", "/.local/state"),
    ));
    for (key, value) in snapshot {
        if let (false, Some(value)) = (DROPPED.contains(&key.as_str()), value) {
            argv.push(assign(key, value));
        }
    }
    argv.push("env".into());
    argv.push(assign("TMUX_START_CODEX_HOMES", &cx.codex_homes));
    argv.push(cx.here.join(PROGRAM).into_os_string());
    argv.extend(args.iter().cloned());
    argv
}

/// Each word as `'word'` with `'\''` for quotes.
fn quote(word: &OsStr) -> Vec<u8> {
    let mut out = vec![b'\''];
    for &b in word.as_bytes() {
        if b == b'\'' {
            out.extend_from_slice(b"'\\''");
        } else {
            out.push(b);
        }
    }
    out.push(b'\'');
    out
}

fn shell_command(cx: &Ctx, argv: &[OsString], gate: &str) -> OsString {
    let mut command = format!("tmux wait-for '{gate}' &&").into_bytes();
    for arg in argv {
        command.push(b' ');
        command.extend(quote(arg));
    }
    let (ok, shell) = cx.tmux(
        &["show-options", "-gv", "default-shell"].map(OsStr::new),
        true,
    );
    let shell = if ok {
        shell
    } else {
        env::var_os("SHELL")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/bin/sh".into())
    };
    command.extend_from_slice(b"; exec ");
    command.extend(quote(&shell));
    OsString::from(std::ffi::OsStr::from_bytes(&command))
}

fn gate() -> String {
    let random = || {
        ta_core::ids::random_hex12().map_or(0, |h| {
            u16::from_str_radix(&h[..4], 16).unwrap_or(0) & 0x7fff
        })
    };
    format!(
        "tmux-agents-chain-{}-{}-{}",
        std::process::id(),
        random(),
        random()
    )
}

/// The new session, or a window in the existing one; its pane ID.
fn create(
    cx: &Ctx,
    session: &OsStr,
    exact: &OsStr,
    exists: bool,
    command: &OsStr,
) -> Res<OsString> {
    let mut target = exact.to_owned();
    target.push(":");
    let mut all = if exists {
        argv("new-window -P -F #{pane_id} -d -t", &[&target])
    } else {
        argv("new-session -d -P -F #{pane_id} -s", &[session])
    };
    all.extend([
        OsStr::new("-n"),
        session,
        OsStr::new("-c"),
        &cx.dir,
        command,
    ]);
    cx.must(&all, false)
}

/// Stop renaming, then release the gate; a failure removes the pane.
fn prepare(cx: &Ctx, pane: &OsStr, gate: &str) -> Res<()> {
    let off = |option: &str| {
        let args = argv(
            "set-option -w -t",
            &[pane, OsStr::new(option), OsStr::new("off")],
        );
        cx.tmux(&args, false).0
    };
    if off("automatic-rename")
        && off("allow-rename")
        && cx.tmux(&argv("wait-for -S", &[OsStr::new(gate)]), false).0
    {
        return Ok(());
    }
    cx.tmux(&argv("kill-pane -t", &[pane]), true);
    die("could not prepare the chain window")
}

pub fn launch(cx: &Ctx, args: &[OsString], snapshot: &[(String, Option<OsString>)]) -> Res<()> {
    let session = session_name(&cx.dir);
    let mut exact = OsString::from("=");
    exact.push(&session);
    let exists = cx.tmux(&argv("has-session -t", &[&exact]), true).0;
    let gate = gate();
    let command = shell_command(cx, &child_argv(cx, args, snapshot), &gate);
    let pane = create(cx, &session, &exact, exists, &command)?;
    prepare(cx, &pane, &gate)?;
    cx.must(&argv("select-window -t", &[&pane]), false)?;
    if is_tty(0) && is_tty(1) {
        let err = cx
            .command("tmux")
            .args(argv("attach-session -t", &[&exact]))
            .exec();
        eprintln!("{PROGRAM}: tmux: {err}");
        return Err(127);
    }
    let mut out = pane.into_vec();
    out.push(b'\n');
    std::io::Write::write_all(&mut std::io::stdout(), &out).map_err(|_| 1u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_names_follow_the_shell_substitutions() {
        assert_eq!(
            session_name(OsStr::new("/w/project's space.v1:api")),
            "project's space_v1_api"
        );
        assert_eq!(session_name(OsStr::new("/")), "root");
    }

    #[test]
    fn words_are_single_quoted_once() {
        assert_eq!(quote(OsStr::new("it's")), b"'it'\\''s'");
        assert_eq!(quote(OsStr::new("")), b"''");
    }
}
