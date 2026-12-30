//! Run another tmux-agents command: this binary under that command's name.
//!
//! While `bin/` still ships the scripts, a file of that name in the bin
//! directory wins, so a renamed install or a suite's stub keeps working.

use std::{
    env,
    ffi::OsString,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

const SCRIPT: &str = "TMUX_AGENTS_RUST_SCRIPT";
const DIR: &str = "TMUX_AGENTS_RUST_DIR";

/// `"$here/NAME"`: the sibling file in `bin`, else this binary as `NAME`.
/// Neither inherits the caller's script hint, which would pick its fallback.
pub fn command(bin: &Path, name: &str) -> Command {
    let sibling = bin.join(name);
    if sibling.is_file() {
        let mut cmd = Command::new(sibling);
        cmd.env_remove(SCRIPT).env_remove(DIR);
        return cmd;
    }
    own(bin, name)
}

/// This binary with `argv[0]` set to `name`; a declined unit still falls
/// back to the scripts in `bin`.
pub fn own(bin: &Path, name: &str) -> Command {
    let mut cmd = Command::new(current());
    cmd.arg0(name).env_remove(SCRIPT).env(DIR, bin);
    cmd
}

/// [`command`] as words for a shell line run later, where `argv[0]` cannot
/// be set: the sibling file, else this binary in its UNIT form (`unit`)
/// with `bin` passed on, as [`own`] does.
pub fn words(bin: &Path, name: &str, unit: &[&str]) -> Vec<OsString> {
    let sibling = bin.join(name);
    if sibling.is_file() {
        return vec![std::path::absolute(&sibling).unwrap_or(sibling).into()];
    }
    let mut dir = OsString::from(format!("{DIR}="));
    dir.push(std::path::absolute(bin).unwrap_or_else(|_| bin.to_owned()));
    let mut argv = vec!["env".into(), dir, current().into_os_string()];
    argv.extend(unit.iter().map(OsString::from));
    argv
}

/// The running binary, resolved through any link it was started by.
pub fn current() -> PathBuf {
    let exe = env::current_exe().unwrap_or_else(|_| "tmux-agents-rs".into());
    exe.canonicalize().unwrap_or(exe)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsStr, fs};

    fn env_of<'a>(cmd: &'a Command, key: &str) -> Option<Option<&'a OsStr>> {
        cmd.get_envs().find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    #[test]
    fn sibling_file_wins_and_drops_the_hints() {
        let dir = env::temp_dir().join(format!("ta-exe-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("tmux-ask"), "").unwrap();
        let cmd = command(&dir, "tmux-ask");
        assert_eq!(cmd.get_program(), dir.join("tmux-ask"));
        assert_eq!(env_of(&cmd, SCRIPT), Some(None));
        assert_eq!(env_of(&cmd, DIR), Some(None));
        let own = command(&dir, "tmux-agents-mission");
        assert_eq!(words(&dir, "tmux-ask", &["ask"]), [dir.join("tmux-ask")]);
        let line = words(&dir, "tmux-mission", &["mission", "run"]);
        fs::remove_dir_all(&dir).unwrap();
        let mut pin = OsString::from(format!("{DIR}="));
        pin.push(&dir);
        let unit = [current().into(), "mission".into(), "run".into()];
        assert_eq!(line, [["env".into(), pin].as_slice(), &unit].concat());
        assert_eq!(own.get_program(), current());
        assert_eq!(env_of(&own, SCRIPT), Some(None));
        assert_eq!(env_of(&own, DIR), Some(Some(dir.as_os_str())));
    }
}
