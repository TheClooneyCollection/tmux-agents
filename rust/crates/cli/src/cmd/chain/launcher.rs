//! `projects_settings` and `projects_start_chain`.
use super::*;
use ta_core::settings::Settings;
use ta_tmux::ports::Projects;

type Loader = Box<dyn FnMut() -> Bytes>;

/// `tmux show-options -g 2>/dev/null` on the default or named server.
fn settings(socket: &[u8]) -> Settings<Loader> {
    let socket = socket.to_vec();
    Settings::new(Box::new(move || {
        let mut cmd = ta_tmux::cmd::command();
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
        let mut l = Self {
            program: "tmux-agents-chain".into(),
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
        self.with_tmux(Command::new(program))
    }

    /// This binary as `name`, with that environment.
    pub(super) fn own(&self, name: &str) -> Command {
        self.with_tmux(crate::self_exe::self_exe(name))
    }

    fn with_tmux(&self, mut cmd: Command) -> Command {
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
        let mut cmd = self.own("tmux-agents-project-config");
        cmd.arg(action).arg(os(&self.read)).arg(os(&self.write));
        cmd
    }
}

impl Projects for Launcher {
    fn tmux(&mut self, args: &[&OsStr]) -> Res<Bytes> {
        self.output(Launcher::tmux(self).args(args))
    }
    fn has_session(&mut self) -> bool {
        let live = Launcher::tmux(self).arg("has-session").status();
        live.is_ok_and(|s| s.success())
    }
    fn start(&mut self, args: &[OsString], env: &[(&str, Bytes)]) -> Res<Bytes> {
        let mut cmd = self.own("tmux-agents");
        cmd.args(args);
        for (key, value) in env {
            cmd.env(key, os(value));
        }
        self.output(&mut cmd)
    }
    fn warn(&mut self, text: &str) {
        eprintln!("{text}");
    }
}
