//! `projects_start_chain` over [`Projects`]: `tmux-agents start chain` in
//! a new window, or the custom main-sequence command's own window.
use super::{trimmed, Bytes, Opts, Res};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use ta_tmux::ports::Projects;

/// The project server's settings the launch depends on.
pub(super) struct Server<'a> {
    pub(super) program: &'a str,
    /// `-L SOCKET`; empty for the caller's own server.
    pub(super) socket: &'a [u8],
    /// The custom main-sequence agent command; empty for a chain.
    pub(super) agent: &'a [u8],
}

fn os(bytes: &[u8]) -> &OsStr {
    OsStr::from_bytes(bytes)
}

/// `die 'unsafe named project socket'` for the default socket.
pub(super) fn safe(p: &mut dyn Projects, program: &str, socket: Bytes) -> Res<Bytes> {
    if socket.is_empty() || socket.ends_with(b"/default") {
        p.warn(&format!("{program}: unsafe named project socket"));
        return Err(1);
    }
    Ok(socket)
}

/// `projects_start_chain`, run as `PANE=$(...)`: errexit is off inside.
pub(super) fn launch(p: &mut dyn Projects, s: &Server, dir: &[u8], o: &Opts) -> Res<Bytes> {
    if !s.agent.is_empty() {
        return custom(p, s.agent, dir, o);
    }
    let mut args: Vec<OsString> = vec!["start".into(), "chain".into(), os(dir).into()];
    args.push("--new-window".into());
    let flags = [
        ("--target", &o.target),
        ("--name", &o.name),
        ("--main-resume", &o.resume),
    ];
    for (flag, value) in flags {
        if !value.is_empty() {
            args.extend([flag.into(), value.clone()]);
        }
    }
    let mut env = Vec::new();
    if !s.socket.is_empty() {
        if !p.has_session() {
            return Err(1);
        }
        let display = |p: &mut dyn Projects, format: &str| {
            let args = ["display", "-p", format].map(OsStr::new);
            p.tmux(&args).map_err(|_| 1u8)
        };
        let socket = display(p, "#{socket_path}")?;
        let socket = safe(p, s.program, socket)?;
        let pane = display(p, "#{pane_id}")?;
        env = vec![
            ("TMUX", socket),
            ("TMUX_PANE", pane.clone()),
            ("FROM_PANE", pane),
        ];
    }
    p.start(&args, &env)
}

/// The window target and name of a custom agent window: the caller's
/// session when no target is given, and the directory's last part.
fn custom_window(p: &mut dyn Projects, dir: &[u8], o: &Opts) -> (Bytes, Bytes, bool) {
    let mut target = o.target.as_bytes().to_vec();
    let detached = !target.is_empty();
    if target.is_empty() {
        let session = p.tmux(&["display", "-p", "#{session_id}"].map(OsStr::new));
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
fn custom(p: &mut dyn Projects, agent: &[u8], dir: &[u8], o: &Opts) -> Res<Bytes> {
    if !o.resume.is_empty() {
        p.warn("warning: resume is unsupported for a custom main-sequence agent command; starting fresh");
    }
    let (target, name, detached) = custom_window(p, dir, o);
    let mut window = vec!["new-window", "-P", "-F", "#{pane_id}"]
        .into_iter()
        .map(OsStr::new)
        .collect::<Vec<_>>();
    if detached {
        window.push(OsStr::new("-d"));
    }
    for (flag, value) in [("-t", &target[..]), ("-n", &name[..]), ("-c", dir)] {
        window.extend([OsStr::new(flag), os(value)]);
    }
    window.push(os(agent));
    let pane = p.tmux(&window)?;
    let mut out = Bytes::new();
    for option in ["automatic-rename", "allow-rename"] {
        let set = ["set-option", "-w", "-t"].map(OsStr::new);
        let args = [
            &set[..],
            &[os(&pane), OsStr::new(option), OsStr::new("off")],
        ]
        .concat();
        let stdout = p.tmux(&args).unwrap_or_default();
        if !stdout.is_empty() {
            out.extend([&stdout[..], b"\n"].concat());
        }
    }
    out.extend([&pane[..], b"\n"].concat());
    Ok(trimmed(out))
}
