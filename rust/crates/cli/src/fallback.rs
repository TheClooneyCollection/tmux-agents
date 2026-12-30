use crate::units::{Legacy, Unit};
use std::{
    env,
    ffi::{OsStr, OsString},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

const SCRIPT: &str = "TMUX_AGENTS_RUST_SCRIPT";
const DIR: &str = "TMUX_AGENTS_RUST_DIR";
const SKIP: &str = "TMUX_AGENTS_RUST_SKIP";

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

pub fn exec(unit: &Unit, args: &[OsString], bin: &Path) -> ExitCode {
    let mut command = match unit.legacy {
        Legacy::Script(file) => Command::new(
            env::var_os(SCRIPT)
                .map(PathBuf::from)
                .unwrap_or_else(|| bin.join(file)),
        ),
        Legacy::Python(file) => {
            let mut cmd = Command::new("python3");
            if unit.name != "board-serve" {
                cmd.arg("-S");
            }
            cmd.arg(bin.join(file));
            cmd
        }
        Legacy::Awk => {
            let mut cmd = Command::new("awk");
            cmd.arg("-f").arg(bin.join("tmux-agents-list.awk"));
            cmd
        }
        Legacy::Work => {
            let mut cmd = Command::new("/bin/bash");
            cmd.arg("-c")
                .arg(r#"here=$0; source "$here/lib.sh" && _agent_work "$@""#)
                .arg(bin);
            cmd
        }
        Legacy::Internal => return crate::usage(),
    };
    // A command link to this binary is no fallback: it would decline again.
    if Path::new(command.get_program()).canonicalize().ok() == Some(ta_core::exe::current()) {
        eprintln!(
            "tmux-agents-rs: {}: no fallback beside this binary",
            unit.name
        );
        return ExitCode::from(127);
    }
    command.args(args).env_remove(SCRIPT).env_remove(DIR);
    // Only impl.sh reads the skip flag; other legacy children must not inherit it.
    if matches!(unit.legacy, Legacy::Script(_) | Legacy::Work) {
        command.env(SKIP, "1");
    } else {
        command.env_remove(SKIP);
    }
    let err = command.exec();
    eprintln!("tmux-agents-rs: {}: {err}", unit.name);
    ExitCode::from(if err.kind() == std::io::ErrorKind::NotFound {
        127
    } else {
        126
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{symlink, PermissionsExt},
        process,
    };

    // Run the same test in a child so exec can replace the entire process.
    #[test]
    fn declined_call() {
        if env::var_os("TA_TEST_EXEC_CHILD").is_some() {
            let stub = Unit {
                name: "stub",
                run: |_| None,
                legacy: Legacy::Script("tmux-stub"),
            };
            let _ = crate::dispatch(&stub, &["two words".into(), "".into()]);
            panic!("exec returned");
        }
        let dir = env::temp_dir().join(format!("ta-fallback-{}", process::id()));
        let bin = dir.join("bin");
        fs::create_dir(&dir).unwrap();
        fs::create_dir(&bin).unwrap();
        let script = bin.join("tmux-stub");
        fs::write(
            &script,
            r#"#!/bin/sh
[ -z "$TMUX_AGENTS_RUST_SCRIPT" ] && [ "$TMUX_AGENTS_RUST_SKIP" = 1 ] && [ "$#" = 2 ] && [ "$1" = "two words" ] && [ -z "$2" ] || exit 1
exit 42
"#,
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        fs::copy(env::current_exe().unwrap(), bin.join("test")).unwrap();
        let link = dir.join("linked");
        symlink(bin.join("test"), &link).unwrap();
        let trace = dir.join("trace");
        fs::write(&trace, "before\n").unwrap();
        let output = Command::new(&link)
            .args(["--exact", "fallback::tests::declined_call"])
            .env_remove("TMUX_AGENTS_RUST_SKIP")
            .env("TA_TEST_EXEC_CHILD", "1")
            .env("TMUX_AGENTS_RUST_TRACE", &trace)
            .output()
            .unwrap();
        // A renamed copy must still see its own siblings, even with an
        // independently installed binary. Do not leak the hint into children.
        let copy = dir.join("renamed");
        fs::rename(script, &copy).unwrap();
        let copied = Command::new(link)
            .args(["--exact", "fallback::tests::declined_call"])
            .env_remove("TMUX_AGENTS_RUST_SKIP")
            .env("TA_TEST_EXEC_CHILD", "1")
            .env(SCRIPT, copy)
            .output()
            .unwrap();
        assert_eq!(copied.status.code(), Some(42), "{copied:?}");
        let events = fs::read_to_string(trace).unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(output.status.code(), Some(42), "{output:?}");
        assert_eq!(events, "before\nstub\tfallback\n");
    }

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

    #[test]
    fn python_legacy_without_skip() {
        if env::var_os("TA_TEST_PY_CHILD").is_some() {
            let stub = Unit {
                name: "stub",
                run: |_| None,
                legacy: Legacy::Python("tmux_agents_stub.py"),
            };
            let _ = crate::dispatch(&stub, &[]);
            panic!("exec returned");
        }
        let dir = env::temp_dir().join(format!("ta-fallback-py-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        let python = dir.join("python3");
        fs::write(
            &python,
            "#!/bin/sh\n[ -z \"${TMUX_AGENTS_RUST_SKIP+x}\" ] || exit 1\nexit 43\n",
        )
        .unwrap();
        fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:/usr/bin:/bin", dir.display());
        let output = Command::new(env::current_exe().unwrap())
            .args(["--exact", "fallback::tests::python_legacy_without_skip"])
            .env("TA_TEST_PY_CHILD", "1")
            .env(SKIP, "1")
            .env(DIR, &dir)
            .env("PATH", path)
            .env_remove("TMUX_AGENTS_RUST_TRACE")
            .output()
            .unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(output.status.code(), Some(43), "{output:?}");
    }
}
