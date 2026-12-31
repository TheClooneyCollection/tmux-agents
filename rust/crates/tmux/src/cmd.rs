use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::process::{Command, Output};

const PERMISSION_DENIED: &str = "permission denied connecting to the tmux server; retry with stdin or one quoted argument, or use narrow escalation if the sandbox requires it";

const INACTIVE: &str = "the tmux server socket is missing or inactive; check TMUX and start or reconnect to the intended server";

/// Bare client for callers that set their own socket, environment or stdio.
pub fn command() -> Command {
    Command::new("tmux")
}

#[derive(Debug)]
pub struct Tmux {
    socket: OsString,
    named: bool,
}

impl Tmux {
    pub fn from_env() -> io::Result<Self> {
        Self::from_tmux(&std::env::var_os("TMUX").unwrap_or_default())
    }

    fn from_tmux(value: &OsStr) -> io::Result<Self> {
        let path = value.as_bytes().split(|&b| b == b',').next().unwrap();
        if path.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "no tmux server running",
            ));
        }
        Ok(Self {
            socket: OsStr::from_bytes(path).into(),
            named: false,
        })
    }

    /// Bare `tmux` on the default server, as bash runs it without `TMUX`.
    pub fn plain() -> Self {
        Self {
            socket: OsString::new(),
            named: false,
        }
    }

    /// The server in `TMUX`, else the default one, as bash's bare `tmux`.
    pub fn from_env_or_plain() -> Self {
        Self::from_env().unwrap_or_else(|_| Self::plain())
    }

    /// Explicit -L socket, independent of the calling pane.
    pub fn named(name: &str) -> io::Result<Self> {
        if name.is_empty() || name.contains('/') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid socket name",
            ));
        }
        Ok(Self {
            socket: name.into(),
            named: true,
        })
    }

    /// A client from `TMUX` runs plain `tmux`, as bash does, so tmux finds
    /// the socket in the inherited `TMUX` and PATH stubs see the same argv.
    pub fn command(&self) -> Command {
        let mut cmd = command();
        if self.named {
            cmd.arg("-L").arg(&self.socket).env_remove("TMUX");
        }
        cmd
    }

    pub fn run(&self, args: &[impl AsRef<OsStr>]) -> io::Result<Output> {
        self.command().args(args).output()
    }

    pub fn checked(&self, args: &[impl AsRef<OsStr>]) -> io::Result<Vec<u8>> {
        let output = self.run(args)?;
        if !output.status.success() {
            return Err(io::Error::other(
                String::from_utf8_lossy(&output.stderr).into_owned(),
            ));
        }
        Ok(output.stdout)
    }

    /// `require_tmux`, with the messages bash prints inside and outside tmux.
    pub fn require_tmux(&self) -> Result<(), String> {
        let output = self.run(&["list-sessions"]).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => "tmux not found".into(),
            _ => e.to_string(),
        })?;
        if output.status.success() {
            return Ok(());
        }
        // `$(tmux list-sessions 2>&1)`.
        let mut both = output.stdout;
        both.extend_from_slice(&output.stderr);
        let error = String::from_utf8_lossy(&both);
        // Bash tests `-n "$TMUX"`; a named socket stands for a set one.
        let inside = self.named || std::env::var_os("TMUX").is_some_and(|v| !v.is_empty());
        Err(diagnose(error.trim_end_matches('\n'), inside))
    }
}

/// `require_tmux`'s message for a failed `tmux list-sessions`.
fn diagnose(error: &str, inside: bool) -> String {
    if error.contains("Operation not permitted") || error.contains("Permission denied") {
        return PERMISSION_DENIED.into();
    }
    if !inside {
        return "no tmux server running".into();
    }
    let gone = [
        "No such file or directory",
        "Connection refused",
        "no server running",
    ];
    if gone.iter().any(|s| error.contains(s)) {
        return INACTIVE.into();
    }
    let detail = if error.is_empty() {
        "tmux list-sessions failed"
    } else {
        error
    };
    format!("could not reach the tmux server: {detail}; check TMUX and socket access")
}

#[test]
fn require_tmux_messages_follow_bash() {
    assert_eq!(diagnose("x: Permission denied", false), PERMISSION_DENIED);
    assert_eq!(
        diagnose("no server running on /x", false),
        "no tmux server running"
    );
    assert_eq!(diagnose("no server running on /x", true), INACTIVE);
    assert_eq!(
        diagnose("", true),
        "could not reach the tmux server: tmux list-sessions failed; check TMUX and socket access"
    );
    assert_eq!(
        diagnose("bad", true),
        "could not reach the tmux server: bad; check TMUX and socket access"
    );
}

#[test]
fn socket_selection() {
    assert!(Tmux::from_tmux(OsStr::new("")).is_err());
    assert!(Tmux::from_tmux(OsStr::new(",1,2")).is_err());
    assert!(Tmux::named("").is_err());
    let client = Tmux::from_tmux(OsStr::new("/tmp/test socket,123,0")).unwrap();
    assert_eq!(client.socket, "/tmp/test socket");
    let plain = client.command();
    assert_eq!(plain.get_program(), "tmux");
    assert_eq!(plain.get_args().count(), 0);
    assert!(plain.get_envs().next().is_none());
    let bare = Tmux::plain().command();
    assert_eq!(bare.get_program(), "tmux");
    assert_eq!(bare.get_args().count(), 0);
    assert!(bare.get_envs().next().is_none());
    let named = Tmux::named("ta-test").unwrap().command();
    let args: Vec<_> = named.get_args().collect();
    assert_eq!(args, ["-L", "ta-test"]);
    assert!(named
        .get_envs()
        .any(|(key, value)| key == "TMUX" && value.is_none()));
}
