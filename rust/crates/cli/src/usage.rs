//! Opt-in local usage log: one `epoch<TAB>unit<TAB>mode` line per command
//! run, in `${XDG_STATE_HOME:-~/.local/state}/tmux-agents/usage.tsv`. It is
//! on only while that file exists, so `touch` starts it and `rm` stops it.
//! Arguments are never recorded and nothing leaves the machine.
use std::{
    env,
    fs::OpenOptions,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// Who ran the command: an agent pane, a person at a terminal, or tmux
/// itself (hooks, key bindings, the status line, `run-shell`).
fn mode(agent: bool, terminal: bool) -> &'static str {
    if agent {
        "agent"
    } else if terminal {
        "terminal"
    } else {
        "tmux"
    }
}

fn path() -> PathBuf {
    let state = env::var_os("XDG_STATE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(".local/state")
        });
    state.join("tmux-agents/usage.tsv")
}

/// Appends one line when the log exists; never creates it.
fn append(log: &Path, line: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().append(true).open(log)?;
    file.write_all(line.as_bytes())
}

fn line(epoch: u64, unit: &str, mode: &str) -> String {
    format!("{epoch}\t{unit}\t{mode}\n")
}

pub fn record(unit: &str) {
    let agent = env::var_os("TMUX_AGENTS_ID").is_some_and(|id| !id.is_empty());
    let mode = mode(agent, io::stdin().is_terminal());
    let epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let _ = append(&path(), &line(epoch, unit, mode));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn modes() {
        assert_eq!(mode(true, true), "agent");
        assert_eq!(mode(true, false), "agent");
        assert_eq!(mode(false, true), "terminal");
        assert_eq!(mode(false, false), "tmux");
    }

    #[test]
    fn logs_only_while_the_file_exists() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("usage.tsv");
        assert!(append(&log, &line(1, "ask", "agent")).is_err());
        assert!(!log.exists());
        fs::write(&log, "").unwrap();
        append(&log, &line(1, "ask", "agent")).unwrap();
        append(&log, &line(2, "board", "tmux")).unwrap();
        assert_eq!(
            fs::read_to_string(&log).unwrap(),
            "1\task\tagent\n2\tboard\ttmux\n"
        );
    }
}
