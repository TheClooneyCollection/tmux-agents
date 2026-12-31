//! Run another tmux-agents command: this binary under that command's name.
//!
//! Test hook: when `TMUX_AGENTS_STUB_DIR` names a directory, a file of the
//! command's name there runs instead, so a suite can record or fake a
//! command (`tmux-ask`, `tmux-agents-board`, ...) without a bin directory.
//! The variable is inherited, and shell lines carry it, so nested calls see
//! the same stubs. Unset, every command is this binary.

use std::{
    env,
    ffi::OsString,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

/// The stub directory variable; see the module docs.
pub const STUB_DIR: &str = "TMUX_AGENTS_STUB_DIR";

/// The hidden first argument that runs a unit: `tmux-agents-rs __unit UNIT
/// [ARGS...]`. Without it the binary is the `tmux-agents` user CLI.
pub const UNIT: &str = "__unit";

/// `TMUX_AGENTS_STUB_DIR` when set and not empty.
pub fn stub_dir() -> Option<PathBuf> {
    env::var_os(STUB_DIR)
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
}

fn stub_in(dir: Option<&Path>, name: &str) -> Option<PathBuf> {
    let file = dir?.join(name);
    file.is_file()
        .then(|| std::path::absolute(&file).unwrap_or(file))
}

/// The stub for `name`, when the test hook provides one.
pub fn stub(name: &str) -> Option<PathBuf> {
    stub_in(stub_dir().as_deref(), name)
}

/// `"$here/NAME"`: the stub of that name, else this binary as `NAME`.
pub fn command(name: &str) -> Command {
    command_in(stub_dir().as_deref(), name)
}

/// [`command`] with the stub directory given, for callers that inject it.
pub fn command_in(stubs: Option<&Path>, name: &str) -> Command {
    match stub_in(stubs, name) {
        Some(file) => Command::new(file),
        None => own(name),
    }
}

/// This binary with `argv[0]` set to `name`, whatever the stubs say.
pub fn own(name: &str) -> Command {
    let mut cmd = Command::new(current());
    cmd.arg0(name);
    cmd
}

/// [`command`] as words for a shell line run later, where `argv[0]` cannot
/// be set: the stub, else this binary as `__unit UNIT...` (`unit`), named by
/// [`linked`] so the line's agents keep the links directory on PATH. A set
/// stub directory rides along as `env TMUX_AGENTS_STUB_DIR=...`.
pub fn words(name: &str, unit: &[&str]) -> Vec<OsString> {
    let dir = stub_dir();
    if let Some(file) = stub_in(dir.as_deref(), name) {
        return vec![file.into()];
    }
    let mut argv = Vec::new();
    if let Some(dir) = dir {
        let mut pin = OsString::from(format!("{STUB_DIR}="));
        pin.push(std::path::absolute(&dir).unwrap_or(dir));
        argv.extend(["env".into(), pin]);
    }
    argv.push(linked().into_os_string());
    argv.extend(unit_words(unit));
    argv
}

/// `__unit UNIT...`, or nothing when `unit` is empty (the user CLI).
pub fn unit_words(unit: &[&str]) -> Vec<OsString> {
    let head = (!unit.is_empty()).then_some(UNIT);
    head.into_iter()
        .chain(unit.iter().copied())
        .map(OsString::from)
        .collect()
}

/// The running binary, resolved through any link it was started by.
pub fn current() -> PathBuf {
    let exe = env::current_exe().unwrap_or_else(|_| "tmux-agents-rs".into());
    exe.canonicalize().unwrap_or(exe)
}

/// This binary by the name it was started under: `BINARY` in the directory
/// of `argv[0]` (or of the PATH entry that holds it) when that resolves to
/// this binary, else [`current`]. An install links every command and
/// `tmux-agents-rs` into one directory, so a line run later starts from that
/// directory again, and the agents it launches find `tmux-ask` by name.
pub fn linked() -> PathBuf {
    let argv0 = env::args_os().next().unwrap_or_default();
    let path = env::var_os("PATH").unwrap_or_default();
    linked_in(Path::new(&argv0), &path, &current()).unwrap_or_else(current)
}

const BINARY: &str = "tmux-agents-rs";

fn linked_in(argv0: &Path, path: &std::ffi::OsStr, exe: &Path) -> Option<PathBuf> {
    let dir = if argv0.components().count() > 1 {
        std::path::absolute(argv0.parent()?).ok()?
    } else {
        env::split_paths(path)
            .filter(|d| d.is_absolute())
            .find(|d| d.join(argv0).is_file())?
    };
    let candidate = dir.join(BINARY);
    (candidate.canonicalize().ok()? == exe).then_some(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn stubs_win_only_inside_the_stub_dir() {
        let dir = env::temp_dir().join(format!("ta-exe-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("tmux-ask"), "").unwrap();
        let found = stub_in(Some(&dir), "tmux-ask");
        let missing = stub_in(Some(&dir), "tmux-agents-mission");
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, Some(dir.join("tmux-ask")));
        assert_eq!(missing, None);
        assert_eq!(stub_in(None, "tmux-ask"), None);
    }

    #[test]
    fn linked_keeps_the_links_directory() {
        use std::os::unix::fs::symlink;
        let dir = env::temp_dir().join(format!("ta-linked-{}", std::process::id()));
        let (links, store) = (dir.join("links"), dir.join("store"));
        fs::create_dir_all(&links).unwrap();
        fs::create_dir_all(&store).unwrap();
        fs::write(store.join(BINARY), "").unwrap();
        let exe = store.join(BINARY).canonicalize().unwrap();
        symlink(&exe, links.join(BINARY)).unwrap();
        symlink(&exe, links.join("tmux-ask")).unwrap();
        let path = env::join_paths([links.clone()]).unwrap();
        let by_path = linked_in("tmux-ask".as_ref(), &path, &exe);
        let by_dir = linked_in(&links.join("tmux-ask"), "".as_ref(), &exe);
        let canonical = linked_in(&exe, "".as_ref(), &exe);
        let other = linked_in(&links.join("tmux-ask"), "".as_ref(), &dir);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(by_path, Some(links.join(BINARY)));
        assert_eq!(by_dir, Some(links.join(BINARY)));
        assert_eq!(canonical, Some(exe));
        assert_eq!(other, None);
    }

    #[test]
    fn units_run_behind_the_hidden_prefix() {
        assert_eq!(unit_words(&["startup"]), ["__unit", "startup"]);
        assert_eq!(
            unit_words(&["mission", "run"]),
            ["__unit", "mission", "run"]
        );
        assert!(unit_words(&[]).is_empty());
    }

    #[test]
    fn own_is_this_binary_under_the_name() {
        let cmd = own("tmux-ask");
        assert_eq!(cmd.get_program(), current());
        assert_eq!(cmd.get_envs().count(), 0);
    }
}
