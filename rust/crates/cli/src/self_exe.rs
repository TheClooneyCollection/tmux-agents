//! `argv[0]` dispatch, and runs of this binary under another command's name.

use crate::{
    fallback::bin_dir,
    units::{Legacy, Unit, LINKS, UNITS},
};
use std::{
    ffi::{OsStr, OsString},
    path::Path,
    process::Command,
};

/// The name that keeps the UNIT form: `tmux-agents-rs UNIT [ARGS...]`.
pub const BINARY: &str = "tmux-agents-rs";

/// What a command name runs: its unit, after the arguments its script added.
pub struct Called {
    pub unit: &'static Unit,
    pub prefix: &'static [&'static str],
}

fn unit(name: &str) -> Option<&'static Unit> {
    UNITS
        .iter()
        .find(|u| u.name == name && !matches!(u.legacy, Legacy::Internal))
}

/// `basename "$0"`'s unit. None keeps the UNIT form, as for `tmux-agents-rs`
/// itself or a copy under a name that is not a command.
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

/// `"$here/NAME"`: this binary as NAME, or the script of that name while
/// `bin/` still ships it.
pub fn self_exe(name: &str) -> Command {
    ta_core::exe::command(&bin_dir(), name)
}

/// [`self_exe`] as shell words, for a command line tmux runs later. Without
/// a sibling script it is this binary, in the UNIT form unless its own name
/// already runs NAME's unit.
pub fn self_argv(name: &str) -> Vec<OsString> {
    let sibling = bin_dir().join(name);
    if sibling.is_file() {
        return vec![std::path::absolute(&sibling).unwrap_or(sibling).into()];
    }
    let exe = ta_core::exe::current();
    let mut argv = vec![exe.clone().into_os_string()];
    let Some(target) = called(OsStr::new(name)) else {
        return argv;
    };
    let own = called(exe.as_os_str()).map(|c| c.unit.name);
    if own != Some(target.unit.name) {
        argv.push(target.unit.name.into());
        argv.extend(target.prefix.iter().map(OsString::from));
    }
    argv
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(argv0: &str) -> Option<(&'static str, Vec<&'static str>)> {
        called(OsStr::new(argv0)).map(|c| (c.unit.name, c.prefix.to_vec()))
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
        assert_eq!(run("tmux-ask-parse"), Some(("ask-parse", vec![])));
        assert_eq!(run("tmux-agents-shell"), Some(("shell", vec![])));
    }

    #[test]
    fn other_names_keep_the_unit_form() {
        for name in ["tmux-agents-rs", "./tmux-agents-rs", "ta-cli-1a2b", "ask"] {
            assert_eq!(run(name), None, "{name}");
        }
        // Internal units are never commands.
        assert_eq!(run("tmux-list-build"), None);
        assert_eq!(run("tmux-agents-term-replay"), None);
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
    fn every_script_unit_has_its_link() {
        for unit in UNITS {
            if let Legacy::Script(file) = unit.legacy {
                let link = LINKS.iter().find(|l| l.name == file);
                assert_eq!(link.map(|l| l.unit), Some(unit.name), "{file}");
            }
        }
    }
}
