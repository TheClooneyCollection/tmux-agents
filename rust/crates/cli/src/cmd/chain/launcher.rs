//! `projects_settings` and `projects_start_chain`.
use super::*;
use crate::fallback::bin_dir;
use ta_core::settings::Settings;

type Loader = Box<dyn FnMut() -> Bytes>;

/// `tmux show-options -g 2>/dev/null` on the default or named server.
fn settings(socket: &[u8]) -> Settings<Loader> {
    let socket = socket.to_vec();
    Settings::new(Box::new(move || {
        let mut cmd = Command::new("tmux");
        if !socket.is_empty() {
            cmd.arg("-L").arg(os(&socket));
        }
        let out = cmd
            .args(["show-options", "-g"])
            .stderr(Stdio::null())
            .output();
        out.map(|o| o.stdout).unwrap_or_default()
    }))
}

/// `settings_get` with an empty default.
fn get(s: &mut Settings<Loader>, env: &str, key: &str) -> Bytes {
    s.get(env::var_os(env).as_deref(), key, "").into_vec()
}

/// `projects_settings` and the launcher's helpers.
pub(super) struct Launcher {
    pub(super) here: PathBuf,
    pub(super) program: String,
    pub(super) socket: Bytes,
    /// `export TMUX` from a live named socket.
    pub(super) tmux_env: Option<Bytes>,
    pub(super) read: Bytes,
    pub(super) write: Bytes,
    pub(super) agent: Bytes,
    pub(super) scan: Bytes,
}

impl Launcher {
    pub(super) fn new() -> Res<Self> {
        let here = bin_dir();
        let script = env::var_os("TMUX_AGENTS_RUST_SCRIPT").unwrap_or_default();
        let program = Path::new(&script).file_name().map(OsStr::to_string_lossy);
        let mut l = Self {
            here: std::path::absolute(&here).unwrap_or(here),
            program: program.map_or("tmux-agents-chain".into(), |p| p.into_owned()),
            socket: Bytes::new(),
            tmux_env: None,
            read: Bytes::new(),
            write: Bytes::new(),
            agent: Bytes::new(),
            scan: Bytes::new(),
        };
        let mut s = settings(b"");
        l.socket = get(
            &mut s,
            "TMUX_MAIN_SEQUENCE_SOCKET",
            "@tmux_agents_main_sequence_socket",
        );
        if !l.socket.is_empty() {
            let live = l.tmux().arg("has-session").stderr(Stdio::null()).status();
            if live.is_ok_and(|s| s.success()) {
                let socket = l.output(l.tmux().args(["display", "-p", "#{socket_path}"]))?;
                l.tmux_env = Some(l.safe(socket)?);
            }
            s = settings(&l.socket);
        }
        let over = get(
            &mut s,
            "TMUX_MAIN_SEQUENCE_CONFIG",
            "@tmux_agents_projects_config",
        );
        l.agent = get(
            &mut s,
            "TMUX_MAIN_SEQUENCE_AGENT",
            "@tmux_agents_main_sequence_agent",
        );
        l.scan = get(
            &mut s,
            "TMUX_CHAIN_SCAN_ROOT",
            "@tmux_agents_chain_scan_root",
        );
        l.files(over);
        Ok(l)
    }

    /// `projects_write` and `projects_read`, with the legacy fallback.
    pub(super) fn files(&mut self, over: Bytes) {
        self.write = over.clone();
        if over.is_empty() {
            let config = Some(var("XDG_CONFIG_HOME")).filter(|v| !v.is_empty());
            let config = config.unwrap_or_else(|| [&var("HOME")[..], b"/.config"].concat());
            self.write = [&config[..], b"/tmux-agents/projects"].concat();
        }
        self.read = self.write.clone();
        let legacy = [&var("HOME")[..], b"/.config/tmux-main-sequence/projects"].concat();
        let missing = Path::new(os(&self.read)).symlink_metadata().is_err();
        if over.is_empty() && missing && Path::new(os(&legacy)).is_file() {
            self.read = legacy;
        }
    }

    /// `die 'unsafe named project socket'` for the default socket.
    pub(super) fn safe(&self, socket: Bytes) -> Res<Bytes> {
        if socket.is_empty() || socket.ends_with(b"/default") {
            eprintln!("{}: unsafe named project socket", self.program);
            return Err(1);
        }
        Ok(socket)
    }

    /// A child with the environment the bash launcher would pass on.
    pub(super) fn command(&self, program: impl AsRef<OsStr>) -> Command {
        let mut cmd = Command::new(program);
        cmd.env_remove("TMUX_AGENTS_RUST_SCRIPT")
            .env_remove("TMUX_AGENTS_RUST_DIR");
        if let Some(tmux) = &self.tmux_env {
            cmd.env("TMUX", os(tmux));
        }
        cmd
    }

    pub(super) fn tmux(&self) -> Command {
        let mut cmd = self.command("tmux");
        if !self.socket.is_empty() {
            cmd.arg("-L").arg(os(&self.socket));
        }
        cmd
    }

    /// `x="$(CMD)"` with stdin and stderr shared; a failure is its status.
    pub(super) fn output(&self, cmd: &mut Command) -> Res<Bytes> {
        let out = cmd
            .stdin(Stdio::inherit())
            .stderr(Stdio::inherit())
            .output();
        let out = out.map_err(|_| 127u8)?;
        if !out.status.success() {
            return Err(code(out.status));
        }
        Ok(trimmed(out.stdout))
    }

    pub(super) fn config(&self, action: &str) -> Command {
        let mut cmd = self.command(self.here.join("tmux-agents-project-config"));
        cmd.arg(action).arg(os(&self.read)).arg(os(&self.write));
        cmd
    }
}

/// `projects_start_chain`, run as `PANE=$(...)`: errexit is off inside.
pub(super) fn launch(l: &Launcher, dir: &[u8], o: &Opts) -> Res<Bytes> {
    if !l.agent.is_empty() {
        return custom(l, dir, o);
    }
    let mut cmd = l.command(l.here.join("tmux-agents"));
    cmd.args(["start", "chain"])
        .arg(os(dir))
        .arg("--new-window");
    let flags = [("--target", &o.target), ("--name", &o.name)];
    for (flag, value) in flags.into_iter().chain([("--main-resume", &o.resume)]) {
        if !value.is_empty() {
            cmd.arg(flag).arg(value);
        }
    }
    if !l.socket.is_empty() {
        let live = l.tmux().arg("has-session").status();
        if !live.is_ok_and(|s| s.success()) {
            return Err(1);
        }
        let display = |format: &str| {
            let out = l.output(l.tmux().args(["display", "-p", format]));
            out.map_err(|_| 1u8)
        };
        let socket = l.safe(display("#{socket_path}")?)?;
        let pane = display("#{pane_id}")?;
        cmd.env("TMUX", os(&socket))
            .env("TMUX_PANE", os(&pane))
            .env("FROM_PANE", os(&pane));
    }
    l.output(&mut cmd)
}

/// The custom `TMUX_MAIN_SEQUENCE_AGENT` window.
fn custom(l: &Launcher, dir: &[u8], o: &Opts) -> Res<Bytes> {
    if !o.resume.is_empty() {
        eprintln!("warning: resume is unsupported for a custom main-sequence agent command; starting fresh");
    }
    let mut target = o.target.clone().into_vec();
    let mut window = l.tmux();
    window.args(["new-window", "-P", "-F", "#{pane_id}"]);
    if target.is_empty() {
        let session = l.output(l.tmux().args(["display", "-p", "#{session_id}"]));
        target = [&session.unwrap_or_default()[..], b":"].concat();
    } else {
        window.arg("-d");
    }
    if !target.contains(&b':') {
        target.push(b':');
    }
    let name = match o.name.as_bytes() {
        b"" => dir.rsplit(|&b| b == b'/').next().unwrap_or(dir),
        name => name,
    };
    let name = if name.is_empty() { b"root" } else { name };
    window.arg("-t").arg(os(&target)).arg("-n").arg(os(name));
    window.arg("-c").arg(os(dir)).arg(os(&l.agent));
    let pane = l.output(&mut window)?;
    let mut out = Bytes::new();
    for option in ["automatic-rename", "allow-rename"] {
        let mut set = l.tmux();
        set.args(["set-option", "-w", "-t"])
            .arg(os(&pane))
            .args([option, "off"]);
        let set = set
            .stdin(Stdio::inherit())
            .stderr(Stdio::inherit())
            .output();
        out.extend(set.map(|s| s.stdout).unwrap_or_default());
    }
    out.extend([&pane[..], b"\n"].concat());
    Ok(trimmed(out))
}
