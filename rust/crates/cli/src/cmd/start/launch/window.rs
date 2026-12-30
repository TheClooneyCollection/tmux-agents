//! Lines 250 to 363: run the launch in a new window (or, outside tmux, a
//! project session), gated until renaming is off, and wait for a frozen
//! chain's bootstrap to publish its profile.
use super::outside;
use super::shell::{argv, base, die, is_tty, Ctx, Res, PROGRAM};
use std::{
    env,
    ffi::{OsStr, OsString},
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        process::CommandExt,
    },
};
use ta_store::paths::Paths;

pub enum Place {
    Outside,
    Target(OsString),
    Here,
}

pub struct Window<'a> {
    pub argv: Vec<OsString>,
    pub name: OsString,
    pub place: Place,
    pub attempt: OsString,
    pub status: OsString,
    pub snapshot: &'a [(String, Option<OsString>)],
}

fn os(s: &str) -> &OsStr {
    OsStr::new(s)
}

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

fn shell_command(cx: &Ctx, words: &[OsString], gate: &str, status: &OsStr) -> OsString {
    let mut command = format!("tmux wait-for '{gate}' &&").into_bytes();
    for arg in words {
        command.push(b' ');
        command.extend(quote(arg));
    }
    if !status.is_empty() {
        let status = quote(status);
        command.extend_from_slice(b"; test ! -e ");
        command.extend_from_slice(&status);
        command.extend_from_slice(b" || test -s ");
        command.extend_from_slice(&status);
        command.extend_from_slice(b" || printf 'failed\\n' > ");
        command.extend_from_slice(&status);
    }
    let (ok, shell) = cx.tmux(&argv("show-options -gv default-shell", &[]), true);
    let shell = if ok {
        shell
    } else {
        env::var_os("SHELL")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/bin/sh".into())
    };
    command.extend_from_slice(b"; exec ");
    command.extend(quote(&shell));
    OsString::from_vec(command)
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

/// Where the window goes: `(session for a new one, target, detached)`.
fn locate(cx: &Ctx, place: &Place, name: &mut OsString) -> Res<(OsString, OsString, bool)> {
    match place {
        Place::Outside => {
            let session = session_name(&cx.dir);
            if name.is_empty() {
                name.clone_from(&session);
            }
            let mut exact = OsString::from("=");
            exact.push(&session);
            if cx.tmux(&argv("has-session -t", &[&exact]), true).0 {
                exact.push(":");
                return Ok((OsString::new(), exact, true));
            }
            Ok((session, OsString::new(), true))
        }
        Place::Target(target) => {
            let mut target = target.clone();
            if !target.as_bytes().contains(&b':') {
                target.push(":");
            }
            Ok((OsString::new(), target, true))
        }
        Place::Here => {
            let pane = super::host::self_pane(cx)?;
            let format = os("#{session_id}");
            let mut target = cx.must(&argv("display -p -t", &[&pane, format]), false)?;
            target.push(":");
            Ok((OsString::new(), target, false))
        }
    }
}

/// The new session, or a window at the target; its pane ID.
fn create(cx: &Ctx, w: &Window, at: &(OsString, OsString, bool), command: &OsStr) -> Res<OsString> {
    let (session, target, detached) = at;
    let mut all = if !session.is_empty() {
        argv("new-session -d -P -F #{pane_id} -s", &[session])
    } else if *detached {
        argv("new-window -P -F #{pane_id} -d -t", &[target])
    } else {
        argv("new-window -P -F #{pane_id} -t", &[target])
    };
    all.extend([os("-n"), &w.name, os("-c"), &cx.dir, command]);
    cx.must(&all, false)
}

/// `remove_start_window`: only the window this bootstrap attempt allocated.
fn remove(cx: &Ctx, pane: &OsStr, attempt: &OsStr) {
    if attempt.is_empty() {
        cx.tmux(&argv("kill-pane -t", &[pane]), true);
        return;
    }
    let id = attempt.to_string_lossy();
    let owned = format!("#{{&&:#{{==:#{{@chain_start_id}},{id}}},#{{||:#{{==:#{{@agent_id}},{id}}},#{{&&:#{{==:#{{@agent_id}},}},#{{==:#{{@agent}},}}}}}}}}");
    let mut kill = OsString::from("kill-pane -t ");
    kill.push(pane);
    cx.tmux(&argv("if-shell -F -t", &[pane, os(&owned), &kill]), true);
}

/// Lines 324 to 331: the records namespace of the allocated pane, and its mark.
fn mark(cx: &Ctx, pane: &OsStr, attempt: &OsStr) -> Res<OsString> {
    if attempt.is_empty() {
        return Ok(OsString::new());
    }
    let socket = cx.must(&argv("display -p -t", &[pane, os("#{socket_path}")]), false)?;
    let (home, state) = (cx.var("HOME").unwrap_or_default(), cx.var("XDG_STATE_HOME"));
    let records = Paths::new(home.into(), state, socket).sessions_dir();
    let records = records.into_os_string();
    cx.must(
        &argv("set-option -p -t", &[pane, os("@chain_start_id"), attempt]),
        false,
    )?;
    Ok(records)
}

/// Stop renaming, then release the gate; a failure removes the pane.
fn prepare(cx: &Ctx, pane: &OsStr, gate: &str, w: &Window) -> Res<()> {
    let off = |option: &str| {
        let args = argv("set-option -w -t", &[pane, os(option), os("off")]);
        cx.tmux(&args, false).0
    };
    if off("automatic-rename")
        && off("allow-rename")
        && cx.tmux(&argv("wait-for -S", &[os(gate)]), false).0
    {
        return Ok(());
    }
    remove(cx, pane, &w.attempt);
    if !w.status.is_empty() {
        let _ = std::fs::remove_file(&w.status);
    }
    die("could not prepare the chain window")
}

/// Lines 339 to 352: wait for the child's ready or failed report.
fn bootstrap(cx: &Ctx, pane: &OsStr, w: &Window, records: &OsStr) -> Res<()> {
    let path = std::path::Path::new(&w.status);
    for _ in 0..400 {
        if path.metadata().is_ok_and(|m| m.len() > 0) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let result = std::fs::read(path).map_err(|err| {
        eprintln!("cat: {}: {err}", path.display());
        1u8
    })?;
    let _ = std::fs::remove_file(path);
    if super::shell::trimmed(result) != "ready" {
        remove(cx, pane, &w.attempt);
        let _ = std::fs::remove_file(std::path::Path::new(records).join(&w.attempt));
        return die("could not publish the chain profile during startup");
    }
    cx.must(
        &argv("set-option -pu -t", &[pane, os("@chain_start_id")]),
        false,
    )
    .map(drop)
}

pub fn open(cx: &Ctx, mut w: Window) -> Res<()> {
    let at = locate(cx, &w.place, &mut w.name)?;
    let outside = matches!(w.place, Place::Outside);
    if outside {
        let mut all = outside::caller_env(cx, w.snapshot);
        all.append(&mut w.argv);
        w.argv = all;
    }
    let gate = gate();
    let command = shell_command(cx, &w.argv, &gate, &w.status);
    let pane = create(cx, &w, &at, &command)?;
    let records = mark(cx, &pane, &w.attempt)?;
    prepare(cx, &pane, &gate, &w)?;
    if !w.status.is_empty() {
        bootstrap(cx, &pane, &w, &records)?;
    }
    if outside {
        cx.must(&argv("select-window -t", &[&pane]), false)?;
        if is_tty(0) && is_tty(1) {
            let mut exact = OsString::from("=");
            exact.push(session_name(&cx.dir));
            let err = cx
                .command("tmux")
                .args(argv("attach-session -t", &[&exact]))
                .exec();
            eprintln!("{PROGRAM}: tmux: {err}");
            return Err(127);
        }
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
