use std::{
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
};

const SCRIPT: &str = "TMUX_AGENTS_RUST_SCRIPT";
const DIR: &str = "TMUX_AGENTS_RUST_DIR";

pub fn bin_dir() -> PathBuf {
    if let Some(dir) = env::var_os(DIR) {
        return dir.into();
    }
    if let Some(script) = env::var_os(SCRIPT) {
        if let Some(parent) = Path::new(&script).parent() {
            return parent.to_owned();
        }
    }
    let exe = env::current_exe()
        .and_then(|p| p.canonicalize())
        .expect("resolve tmux-agents-rs");
    let dir = exe.parent().expect("executable directory");
    // Installed binaries live with the scripts. Cargo builds live under rust/target/.
    if dir.join("tmux-agents").is_file() {
        return dir.to_owned();
    }
    for parent in dir.ancestors() {
        if parent.ends_with("rust/target") {
            return parent.parent().unwrap().parent().unwrap().join("bin");
        }
    }
    // A cached release binary: the command links that started it sit with
    // the scripts' links, as ~/.local/bin/tmux-ask does.
    started_from()
        .filter(|d| d.join("tmux-agents").is_file())
        .unwrap_or_else(|| dir.to_owned())
}

/// The directory of the link or path this process was started by: argv[0]
/// as given, else the first PATH entry holding a file of that name.
fn started_from() -> Option<PathBuf> {
    started_dir(&env::args_os().next()?, &env::var_os("PATH")?)
}

fn started_dir(argv0: &OsStr, path: &OsStr) -> Option<PathBuf> {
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
    use std::{fs, process};
    #[test]
    fn started_dir_reads_argv0_then_path() {
        let dir = env::temp_dir().join(format!("ta-started-{}", process::id()));
        let (one, two) = (dir.join("one"), dir.join("two"));
        fs::create_dir_all(&one).unwrap();
        fs::create_dir_all(&two).unwrap();
        fs::write(two.join("tmux-ask"), "").unwrap();
        let path = env::join_paths(["rel".into(), one.clone(), two.clone()]).unwrap();
        let found = started_dir("tmux-ask".as_ref(), &path);
        let missing = started_dir("tmux-peek".as_ref(), &path);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, Some(two));
        assert_eq!(missing, None);
        let given = started_dir("/opt/b/tmux-ask".as_ref(), "".as_ref());
        assert_eq!(given, Some(PathBuf::from("/opt/b")));
    }
}
