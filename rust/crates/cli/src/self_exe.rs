//! `argv[0]` dispatch, and runs of this binary under another command's name.

use crate::units::{Unit, LINKS, UNITS};
use std::{
    env,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::Command,
};

/// The binary's own name: the `tmux-agents` user CLI, with units behind
/// `tmux-agents-rs __unit UNIT [ARGS...]`.
pub const BINARY: &str = "tmux-agents-rs";

/// What a command name runs: its unit, after the arguments its script added.
pub struct Called {
    pub unit: &'static Unit,
    pub prefix: &'static [&'static str],
}

fn unit(name: &str) -> Option<&'static Unit> {
    UNITS.iter().find(|u| u.name == name && u.public)
}

/// `basename "$0"`'s unit. None leaves the choice to the arguments, as for
/// `tmux-agents-rs` itself or a copy under a name that is not a command.
pub fn called(argv0: &OsStr) -> Option<Called> {
    let base = Path::new(argv0).file_name()?.to_str()?;
    if base == BINARY {
        return None;
    }
    if let Some(link) = LINKS.iter().find(|l| l.name == base) {
        let unit = unit(link.unit)?;
        let prefix = link.prefix;
        return Some(Called { unit, prefix });
    }
    // Names with no row: tmux-agents-SUB runs SUB, tmux-X runs X.
    let sub = base.strip_prefix("tmux-agents-").and_then(unit);
    let unit = sub.or_else(|| base.strip_prefix("tmux-").and_then(unit))?;
    Some(Called { unit, prefix: &[] })
}

/// The names `install.sh` links to this binary.
pub fn names() -> impl Iterator<Item = &'static str> {
    LINKS.iter().map(|l| l.name)
}

/// `"$here/NAME"`: this binary as NAME, or a test stub of that name
/// (`TMUX_AGENTS_STUB_DIR`, see [`ta_core::exe`]).
pub fn self_exe(name: &str) -> Command {
    ta_core::exe::command(name)
}

/// [`self_exe`] as shell words, for a command line tmux runs later: this
/// binary as `__unit` NAME's unit, or its stub.
pub fn self_argv(name: &str) -> Vec<OsString> {
    let Some(target) = called(OsStr::new(name)) else {
        return ta_core::exe::words(name, &[]);
    };
    let mut unit = vec![target.unit.name];
    unit.extend(target.prefix);
    ta_core::exe::words(name, &unit)
}

/// [`self_argv`] as one shell-quoted line.
pub fn self_line(name: &str) -> String {
    shell_line(&self_argv(name))
}

/// WORDS shell-quoted and joined by spaces.
pub fn shell_line<S: AsRef<OsStr>>(words: &[S]) -> String {
    let quoted: Vec<Vec<u8>> = words
        .iter()
        .map(|w| ta_core::launch::shell_quote(w.as_ref().as_encoded_bytes()))
        .collect();
    String::from_utf8_lossy(&quoted.join(&b' ')).into_owned()
}

/// The program name for messages: `basename "$0"` when this process was
/// started as a command, else `default` (the bare binary).
pub fn program(default: &str) -> String {
    let argv0 = env::args_os().next().unwrap_or_default();
    let base = Path::new(&argv0).file_name().and_then(OsStr::to_str);
    match base {
        Some(name) if name.starts_with("tmux-") => name.into(),
        _ => default.into(),
    }
}

/// The directory of the command this process was started as: `argv[0]`'s
/// directory, else the first absolute PATH entry holding that name, else
/// this binary's. A launched agent gets it first on PATH, as bash put
/// `$here` there.
pub fn started_dir() -> PathBuf {
    let argv0 = env::args_os().next().unwrap_or_default();
    let path = env::var_os("PATH").unwrap_or_default();
    started_in(&argv0, &path).unwrap_or_else(|| {
        let exe = ta_core::exe::current();
        exe.parent().map_or_else(PathBuf::new, Path::to_owned)
    })
}

fn started_in(argv0: &OsStr, path: &OsStr) -> Option<PathBuf> {
    let argv0 = Path::new(argv0);
    if argv0.components().count() > 1 {
        return std::path::absolute(argv0.parent()?).ok();
    }
    env::split_paths(path)
        .filter(|d| d.is_absolute())
        .find(|d| d.join(argv0).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(argv0: &str) -> Option<(&'static str, Vec<&'static str>)> {
        called(OsStr::new(argv0)).map(|c| (c.unit.name, c.prefix.to_vec()))
    }

    #[test]
    fn started_in_reads_argv0_then_path() {
        use std::{fs, process};
        let dir = env::temp_dir().join(format!("ta-started-{}", process::id()));
        let (one, two) = (dir.join("one"), dir.join("two"));
        fs::create_dir_all(&one).unwrap();
        fs::create_dir_all(&two).unwrap();
        fs::write(two.join("tmux-ask"), "").unwrap();
        let path = env::join_paths(["rel".into(), one.clone(), two.clone()]).unwrap();
        let found = started_in("tmux-ask".as_ref(), &path);
        let missing = started_in("tmux-peek".as_ref(), &path);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, Some(two));
        assert_eq!(missing, None);
        let given = started_in("/opt/b/tmux-ask".as_ref(), "".as_ref());
        assert_eq!(given, Some(PathBuf::from("/opt/b")));
    }

    #[test]
    fn command_names_pick_their_unit() {
        assert_eq!(run("tmux-agents"), Some(("agents", vec![])));
        assert_eq!(run("/usr/local/bin/tmux-ask"), Some(("ask", vec![])));
        assert_eq!(run("tmux-agent-report"), Some(("report", vec![])));
        assert_eq!(run("tmux-agents-board"), Some(("board-ui", vec![])));
        assert_eq!(run("tmux-agents-mission"), Some(("mission", vec!["run"])));
        let config = Some(("config", vec!["project"]));
        assert_eq!(run("tmux-agents-project-config"), config);
        let digest = Some(("notes-digest", vec![]));
        assert_eq!(run("tmux-agents-notes-digest.sh"), digest);
    }

    #[test]
    fn unlisted_names_follow_the_rules() {
        assert_eq!(
            run("tmux-agents-board-serve"),
            Some(("board-serve", vec![]))
        );
        assert_eq!(run("tmux-agents-peek"), Some(("peek", vec![])));
        assert_eq!(run("tmux-agents-shell"), Some(("shell", vec![])));
    }

    #[test]
    fn other_names_keep_the_unit_form() {
        for name in ["tmux-agents-rs", "./tmux-agents-rs", "ta-cli-1a2b", "ask"] {
            assert_eq!(run(name), None, "{name}");
        }
        // Internal units are never commands.
        assert_eq!(run("tmux-fixture"), None);
        assert_eq!(run("tmux-agents-term-replay"), None);
        assert_eq!(run("tmux-ask-parse"), None);
        assert_eq!(run("tmux-work"), None);
    }

    #[test]
    fn every_link_runs_a_command_unit_once() {
        let mut seen: Vec<&str> = names().collect();
        for name in &seen {
            assert!(name.starts_with("tmux-"), "{name}");
            assert!(run(name).is_some(), "{name}");
        }
        let count = seen.len();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), count, "duplicate link");
    }

    #[test]
    fn every_link_targets_a_public_unit() {
        for link in LINKS {
            assert!(unit(link.unit).is_some(), "{}", link.name);
        }
    }
}
