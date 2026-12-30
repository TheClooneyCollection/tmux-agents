//! The project naming helpers from `bin/lib.sh` that spawn and connect
//! both need (M151 T97m): `agents_session_for` and the session half of
//! `pane_project`. Callers keep their own tmux reads and their stderr.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::process::{Command, Stdio};
use ta_tmux::cmd::Tmux;

/// `settings_get AGENTS_PREFIX TMUX_AGENTS_PREFIX @tmux_agents_session_prefix agents`.
pub(crate) fn prefix(tmux: &Tmux) -> String {
    let mut settings = ta_tmux::options::settings(Some(tmux));
    let key = "@tmux_agents_session_prefix";
    let value = ta_tmux::options::get(&mut settings, "TMUX_AGENTS_PREFIX", key, "agents");
    value.to_string_lossy().into_owned()
}

/// `basename PATH`.
fn basename(path: &[u8]) -> &[u8] {
    let end = path.len() - path.iter().rev().take_while(|&&b| b == b'/').count();
    if end == 0 {
        return if path.is_empty() { b"" } else { b"/" };
    }
    let path = &path[..end];
    let start = path.iter().rposition(|&b| b == b'/').map_or(0, |i| i + 1);
    &path[start..]
}

/// `LC_ALL=C tr -c 'A-Za-z0-9_-' '-'`, byte by byte.
fn session_safe(name: &[u8]) -> String {
    let keep = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    let safe = name.iter().map(|&b| if keep(b) { b as char } else { '-' });
    safe.collect()
}

/// `git -C DIR rev-parse --show-toplevel 2>/dev/null`, else `DIR`.
fn git_root(dir: &OsStr) -> Vec<u8> {
    let mut git = Command::new("git");
    git.arg("-C")
        .arg(dir)
        .args(["rev-parse", "--show-toplevel"]);
    let out = git.stdin(Stdio::null()).stderr(Stdio::null()).output();
    match out {
        Ok(mut o) if o.status.success() => {
            while o.stdout.last() == Some(&b'\n') {
                o.stdout.pop();
            }
            o.stdout
        }
        _ => dir.as_bytes().to_vec(),
    }
}

/// `agents_session_for DIR` with the prefix already read.
pub(crate) fn session_with(prefix: &str, dir: &OsStr) -> String {
    let root = git_root(dir);
    let home = std::env::var_os("HOME").unwrap_or_default();
    if root == home.as_bytes() {
        return format!("{prefix}-home");
    }
    format!("{prefix}-{}", session_safe(basename(&root)))
}

/// The project of a pane in `session`, and whether that is a hidden agents
/// session; any other pane's project comes from `dir()`, its directory.
pub(crate) fn project(
    prefix: &str,
    session: String,
    dir: impl FnOnce() -> String,
) -> (String, bool) {
    let lead = format!("{prefix}-");
    let hidden = session.starts_with(&lead);
    let p = match hidden {
        true => session,
        false => session_with(prefix, dir().as_ref()),
    };
    (p.strip_prefix(&lead).unwrap_or(&p).to_owned(), hidden)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basename_follows_the_utility() {
        assert_eq!(basename(b"/a/b"), b"b");
        assert_eq!(basename(b"/a/b//"), b"b");
        assert_eq!(basename(b"b"), b"b");
        assert_eq!(basename(b"///"), b"/");
        assert_eq!(basename(b""), b"");
    }

    #[test]
    fn session_names_replace_unsafe_bytes() {
        assert_eq!(session_safe(b"my.proj:x y"), "my-proj-x-y");
        assert_eq!(session_safe(b"A_b-9"), "A_b-9");
        assert_eq!(session_safe(b"/"), "-");
        assert_eq!(session_safe("é proj".as_bytes()), "---proj");
    }

    #[test]
    fn a_failed_git_root_is_the_directory() {
        let dir = std::env::temp_dir().join("ta-no-such-dir-for-session");
        assert_eq!(git_root(dir.as_os_str()), dir.as_os_str().as_bytes());
        assert_eq!(
            session_with("agents", dir.as_os_str()),
            "agents-ta-no-such-dir-for-session"
        );
    }

    #[test]
    fn hidden_sessions_name_their_project() {
        let never = || unreachable!("a hidden session reads no directory");
        assert_eq!(
            project("agents", "agents-x".into(), never),
            ("x".into(), true)
        );
    }
}
