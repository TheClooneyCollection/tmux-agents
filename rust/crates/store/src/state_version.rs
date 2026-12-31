//! The state format marker: `<state>/tmux-agents/state-version`, a JSON
//! object `{"version": N}`. No marker is format 1, the formats every
//! release up to 3.x reads and writes. `tmux-agents migrate` converts the
//! stores and writes the marker last; writers use the new formats only
//! when it says so, so an unmigrated state keeps working.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The highest format this binary reads and writes.
pub const SUPPORTED: u32 = 2;

/// The file name under the `tmux-agents` state base.
pub const FILE: &str = "state-version";

/// Each format and the first release that reads it.
const RELEASES: [(u32, &str); 1] = [(2, "4.0.0")];

/// What the marker says.
#[derive(Debug, PartialEq, Eq)]
pub enum Marker {
    /// A format number; no marker is 1.
    Format(u32),
    /// A marker that is not `{"version": N}` with N a positive integer.
    Unreadable,
}

/// The marker path under the state base (`<state>/tmux-agents`).
pub fn path(base: &Path) -> PathBuf {
    base.join(FILE)
}

/// The marker under `base`; a missing marker is format 1.
pub fn read(base: &Path) -> io::Result<Marker> {
    match fs::read(path(base)) {
        Ok(raw) => Ok(parse(&raw)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Marker::Format(1)),
        Err(e) => Err(e),
    }
}

fn parse(raw: &[u8]) -> Marker {
    let value: Option<serde_json::Value> = serde_json::from_slice(raw).ok();
    value
        .as_ref()
        .and_then(|v| v.get("version"))
        .and_then(serde_json::Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n >= 1)
        .map_or(Marker::Unreadable, Marker::Format)
}

/// Whether writers use the format 2 layouts: the marker of this process's
/// state (`$XDG_STATE_HOME`, `$HOME`) says 2 or more. Read once per process.
pub fn writes_new() -> bool {
    static NEW: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *NEW.get_or_init(|| {
        let paths = crate::paths::Paths::from_env();
        matches!(read(paths.base()), Ok(Marker::Format(n)) if n >= 2)
    })
}

/// The marker's bytes for `version`.
pub fn render(version: u32) -> Vec<u8> {
    format!("{{\"version\":{version}}}\n").into_bytes()
}

/// The one line a command prints when this binary cannot use the state at
/// `base`, or `None` when it can.
pub fn refusal(base: &Path) -> Option<String> {
    refusal_for(read(base), SUPPORTED)
}

fn refusal_for(marker: io::Result<Marker>, supported: u32) -> Option<String> {
    match marker {
        Ok(Marker::Format(n)) if n <= supported => None,
        Ok(Marker::Format(n)) => Some(match RELEASES.iter().find(|(v, _)| *v == n) {
            Some((_, release)) => {
                format!("tmux-agents: state is format {n}; install tmux-agents {release} or later")
            }
            None => format!("tmux-agents: state is format {n}; install a newer tmux-agents"),
        }),
        Ok(Marker::Unreadable) => Some(format!(
            "tmux-agents: unreadable state format marker {FILE}; reinstall tmux-agents"
        )),
        Err(e) => Some(format!("tmux-agents: cannot read {FILE}: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_parse_and_render() {
        assert_eq!(parse(&render(2)), Marker::Format(2));
        assert_eq!(parse(b"{\"version\": 1}"), Marker::Format(1));
        for bad in [
            &b""[..],
            b"2",
            b"{\"version\":0}",
            b"{\"version\":\"2\"}",
            b"{}",
        ] {
            assert_eq!(parse(bad), Marker::Unreadable, "{bad:?}");
        }
    }

    #[test]
    fn old_binaries_refuse_newer_state_with_one_line() {
        assert_eq!(refusal_for(Ok(Marker::Format(1)), 1), None);
        assert_eq!(refusal_for(Ok(Marker::Format(2)), 2), None);
        let line = refusal_for(Ok(Marker::Format(2)), 1).unwrap();
        assert_eq!(
            line,
            "tmux-agents: state is format 2; install tmux-agents 4.0.0 or later"
        );
        assert!(refusal_for(Ok(Marker::Format(9)), 2)
            .unwrap()
            .contains("a newer"));
        assert!(refusal_for(Ok(Marker::Unreadable), 2).is_some());
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        assert!(refusal_for(Err(denied), 2).is_some());
    }

    #[test]
    fn a_missing_marker_is_format_one() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()).unwrap(), Marker::Format(1));
        assert_eq!(refusal(dir.path()), None);
        fs::write(path(dir.path()), render(2)).unwrap();
        assert_eq!(read(dir.path()).unwrap(), Marker::Format(2));
        assert_eq!(refusal(dir.path()), None);
        fs::write(path(dir.path()), render(SUPPORTED + 1)).unwrap();
        assert!(refusal(dir.path()).is_some());
    }
}
