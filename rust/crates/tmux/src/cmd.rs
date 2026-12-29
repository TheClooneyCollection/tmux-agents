use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::process::{Command, Output};

const INACTIVE: &str = "the tmux server socket is missing or inactive; check TMUX and start or reconnect to the intended server";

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

    pub fn command(&self) -> Command {
        let mut cmd = Command::new("tmux");
        cmd.arg(if self.named { "-L" } else { "-S" })
            .arg(&self.socket);
        if self.named {
            cmd.env_remove("TMUX");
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

    pub fn require_tmux(&self) -> Result<(), String> {
        let output = self.run(&["list-sessions"]).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => "tmux not found".into(),
            _ => e.to_string(),
        })?;
        if output.status.success() {
            return Ok(());
        }
        let error = String::from_utf8_lossy(&output.stderr);
        let error = error.trim_end_matches('\n');
        if error.contains("Operation not permitted") || error.contains("Permission denied") {
            return Err("permission denied connecting to the tmux server; retry with stdin or one quoted argument, or use narrow escalation if the sandbox requires it".into());
        }
        if [
            "No such file or directory",
            "Connection refused",
            "no server running",
        ]
        .iter()
        .any(|s| error.contains(s))
        {
            return Err(INACTIVE.into());
        }
        let detail = if error.is_empty() {
            "tmux list-sessions failed"
        } else {
            error
        };
        Err(format!(
            "could not reach the tmux server: {detail}; check TMUX and socket access"
        ))
    }
}

#[test]
fn socket_selection() {
    assert!(Tmux::from_tmux(OsStr::new("")).is_err());
    assert!(Tmux::from_tmux(OsStr::new(",1,2")).is_err());
    assert!(Tmux::named("").is_err());
    let client = Tmux::from_tmux(OsStr::new("/tmp/test socket,123,0")).unwrap();
    assert_eq!(client.socket, "/tmp/test socket");
}
