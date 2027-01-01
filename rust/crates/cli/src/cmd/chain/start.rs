//! `projects_start_chain` on the project server: `tmux-agents start chain`
//! in a new window, or the custom main-sequence command's own window.
use super::{launcher::Launcher, trimmed, Bytes, Opts, Res};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;

fn os(bytes: &[u8]) -> &OsStr {
    OsStr::from_bytes(bytes)
}

/// `tmux [-L SOCKET] ARGS`, stdin and stderr shared.
fn tmux<S: AsRef<OsStr>>(l: &Launcher, args: &[S]) -> Res<Bytes> {
    l.output(l.tmux().args(args))
}

/// `projects_start_chain`, run as `PANE=$(...)`: errexit is off inside.
pub(super) fn launch(l: &Launcher, dir: &[u8], o: &Opts) -> Res<Bytes> {
    if !l.agent.is_empty() {
        return custom(l, dir, o);
    }
    let mut cmd = l.own("tmux-agents");
    cmd.args(["start", "chain"])
        .arg(os(dir))
        .arg("--new-window");
    let flags = [
        ("--target", &o.target),
        ("--name", &o.name),
        ("--main-resume", &o.resume),
    ];
    for (flag, value) in flags {
        if !value.is_empty() {
            cmd.arg(flag).arg(value);
        }
    }
    if !l.socket.is_empty() {
        let live = l.tmux().arg("has-session").status();
        if !live.is_ok_and(|s| s.success()) {
            return Err(1);
        }
        let display = |format| tmux(l, &["display", "-p", format]).map_err(|_| 1u8);
        let socket = l.safe(display("#{socket_path}")?)?;
        let pane = display("#{pane_id}")?;
        cmd.env("TMUX", os(&socket));
        cmd.env("TMUX_PANE", os(&pane)).env("FROM_PANE", os(&pane));
    }
    l.output(&mut cmd)
}

/// The window target and name of a custom agent window: the caller's
/// session when no target is given, and the directory's last part.
fn custom_window(l: &Launcher, dir: &[u8], o: &Opts) -> (Bytes, Bytes, bool) {
    let mut target = o.target.as_bytes().to_vec();
    let detached = !target.is_empty();
    if target.is_empty() {
        let session = tmux(l, &["display", "-p", "#{session_id}"]);
        target = [&session.unwrap_or_default()[..], b":"].concat();
    }
    if !target.contains(&b':') {
        target.push(b':');
    }
    let name = match o.name.as_bytes() {
        b"" => dir.rsplit(|&b| b == b'/').next().unwrap_or(dir),
        name => name,
    };
    let name = if name.is_empty() { b"root" } else { name };
    (target, name.to_vec(), detached)
}

/// The custom `TMUX_MAIN_SEQUENCE_AGENT` window, renaming turned off.
fn custom(l: &Launcher, dir: &[u8], o: &Opts) -> Res<Bytes> {
    if !o.resume.is_empty() {
        eprintln!("warning: resume is unsupported for a custom main-sequence agent command; starting fresh");
    }
    let (target, name, detached) = custom_window(l, dir, o);
    let mut window: Vec<OsString> = ["new-window", "-P", "-F", "#{pane_id}"]
        .map(Into::into)
        .into();
    if detached {
        window.push("-d".into());
    }
    for (flag, value) in [("-t", &target[..]), ("-n", &name[..]), ("-c", dir)] {
        window.extend([flag.into(), os(value).into()]);
    }
    window.push(os(&l.agent).into());
    let pane = tmux(l, &window)?;
    let mut out = Bytes::new();
    for option in ["automatic-rename", "allow-rename"] {
        let args = [
            OsStr::new("set-option"),
            "-w".as_ref(),
            "-t".as_ref(),
            os(&pane),
        ];
        let args = [&args[..], &[option.as_ref(), "off".as_ref()]].concat();
        let stdout = tmux(l, &args).unwrap_or_default();
        if !stdout.is_empty() {
            out.extend([&stdout[..], b"\n"].concat());
        }
    }
    out.extend([&pane[..], b"\n"].concat());
    Ok(trimmed(out))
}
