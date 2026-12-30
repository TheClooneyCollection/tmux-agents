use std::{
    env,
    ffi::{OsStr, OsString},
    fs, io,
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::{DirBuilderExt, MetadataExt},
    },
    path::{Path, PathBuf},
    process::Command,
};

pub struct Paths {
    base: PathBuf,
    socket: OsString,
    home: PathBuf,
}

impl Paths {
    pub fn from_env() -> Self {
        Self::new(
            env::var_os("HOME").unwrap_or_default().into(),
            env::var_os("XDG_STATE_HOME"),
            env::var_os("TMUX").unwrap_or_default(),
        )
    }
    pub fn new(home: PathBuf, xdg: Option<OsString>, tmux: OsString) -> Self {
        let state = xdg
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/state"));
        let socket =
            OsStr::from_bytes(tmux.as_bytes().split(|&c| c == b',').next().unwrap()).to_owned();
        Self {
            base: state.join("tmux-agents"),
            socket,
            home,
        }
    }
    // Python core uses direct outside tmux. Shell session helpers use default.
    pub fn state_root(&self) -> PathBuf {
        self.base.join(
            Path::new(&self.socket)
                .file_name()
                .unwrap_or(OsStr::new("direct")),
        )
    }
    fn shell_socket(&self) -> &OsStr {
        OsStr::from_bytes(
            self.socket
                .as_bytes()
                .rsplit(|&c| c == b'/')
                .next()
                .unwrap(),
        )
    }
    fn shell_root(&self) -> PathBuf {
        let name = self.shell_socket();
        self.base.join(if name.is_empty() {
            OsStr::new("default")
        } else {
            name
        })
    }
    pub fn sessions_dir(&self) -> PathBuf {
        self.shell_root().join("sessions")
    }
    pub fn messages_dir(&self) -> PathBuf {
        self.shell_root().join("messages")
    }
    pub fn mailbox_root(&self) -> PathBuf {
        self.shell_root().join("mailbox")
    }
    pub fn message_queue_dir(&self) -> PathBuf {
        // SAFETY: geteuid has no preconditions.
        let uid = unsafe { libc::geteuid() };
        let name = if self.socket.is_empty() {
            OsStr::new("default")
        } else {
            self.shell_socket()
        };
        PathBuf::from(format!("/tmp/tmux-agents-{uid}/queue")).join(name)
    }
    pub fn mission_directory(&self, project: &Path) -> io::Result<PathBuf> {
        let root = mission_root(project)?;
        let root = rev_parse(&root, "--show-toplevel").unwrap_or(root);
        let name = if root == self.home {
            "home".to_owned()
        } else {
            root.file_name()
                .unwrap_or(root.as_os_str())
                .as_bytes()
                .iter()
                .map(|&b| match b {
                    b'_' | b'-' => b as char,
                    _ if b.is_ascii_alphanumeric() => b as char,
                    _ => '-',
                })
                .collect()
        };
        Ok(self.base.join("missions").join(name))
    }
}

fn rev_parse(dir: &Path, flag: &str) -> Option<PathBuf> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", flag])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let mut path = out.stdout;
    while path.last() == Some(&b'\n') {
        path.pop();
    }
    Some(OsString::from_vec(path).into())
}

/// `mission_root`: `cd "$common/.." && pwd -P`. Bash's `cd` is logical,
/// so `..` drops the previous component before symlinks resolve.
pub fn mission_root(project: &Path) -> io::Result<PathBuf> {
    match rev_parse(project, "--git-common-dir") {
        Some(common) => logical(&project.join(common).join("..")).canonicalize(),
        None => Ok(project.to_owned()),
    }
}

/// The path with `.` and `NAME/..` removed as text, as `cd -L` does.
fn logical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir
                if matches!(out.components().next_back(), Some(Component::Normal(_))) =>
            {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

pub fn identity_lock() -> PathBuf {
    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    format!("/tmp/tmux-agents-{uid}/queue/.identity.lock").into()
}

pub fn socket_dir() -> io::Result<PathBuf> {
    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    checked_run_dir(Path::new(&format!("/tmp/tmux-agents-{uid}")), uid)
}

fn checked_run_dir(base: &Path, uid: u32) -> io::Result<PathBuf> {
    let run = base.join("run");
    for path in [base, run.as_path()] {
        if let Err(e) = fs::DirBuilder::new().mode(0o700).create(path) {
            if e.kind() != io::ErrorKind::AlreadyExists {
                return Err(e);
            }
        }
        let info = path.symlink_metadata()?;
        let unsafe_mode = if path == base {
            info.mode() & 0o022 != 0
        } else {
            info.mode() & 0o7777 != 0o700
        };
        if !info.is_dir() || info.uid() != uid || unsafe_mode {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("unsafe socket directory: {}", path.display()),
            ));
        }
    }
    Ok(run)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shell_paths() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
        for xdg in [None, Some("/custom state")] {
            for tmux in ["", "/tmp/example/named,12,0", "direct"] {
                let paths = Paths::new("/fake home".into(), xdg.map(Into::into), tmux.into());
                let mut shell = Command::new("/bin/bash");
                shell
                    .current_dir(repo)
                    .env("HOME", "/fake home")
                    .env("TMUX", tmux)
                    .env_remove("XDG_STATE_HOME")
                    .env_remove("BASH_ENV");
                if let Some(value) = xdg {
                    shell.env("XDG_STATE_HOME", value);
                }
                let output = shell
                    .args([
                        "-ec",
                        r#"
                    source ../../../bin/lib.sh
                    sessions_dir
                    messages_dir
                    mailbox_root
                    message_queue_dir
                    mission_root
                    mission_directory
                    printf '/tmp/tmux-agents-%s/queue/.identity.lock\n' "$(id -u)"
                "#,
                    ])
                    .output()
                    .unwrap();
                assert!(output.status.success(), "{:?}", output.stderr);
                let expected = [
                    paths.sessions_dir(),
                    paths.messages_dir(),
                    paths.mailbox_root(),
                    paths.message_queue_dir(),
                    mission_root(repo).unwrap(),
                    paths.mission_directory(repo).unwrap(),
                    identity_lock(),
                ];
                assert_eq!(
                    String::from_utf8(output.stdout)
                        .unwrap()
                        .lines()
                        .map(PathBuf::from)
                        .collect::<Vec<_>>(),
                    expected
                );
                assert_eq!(
                    paths.state_root(),
                    Path::new(xdg.unwrap_or("/fake home/.local/state"))
                        .join("tmux-agents")
                        .join(if tmux.starts_with('/') {
                            "named"
                        } else {
                            "direct"
                        })
                );
            }
        }
    }

    #[test]
    fn socket_permissions() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let base = env::temp_dir().join(format!("ta-run-{}", std::process::id()));
        let uid = unsafe { libc::getuid() };
        let run = checked_run_dir(&base, uid).unwrap();
        assert_eq!(run, base.join("run"));
        fs::set_permissions(&run, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            checked_run_dir(&base, uid).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        fs::remove_dir(&run).unwrap();
        symlink(&base, &run).unwrap();
        assert!(checked_run_dir(&base, uid).is_err());
        fs::remove_file(run).unwrap();
        fs::remove_dir(base).unwrap();
    }
}
