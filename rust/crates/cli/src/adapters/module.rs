//! `agents_module UNIT` from `bin/impl.sh` for a selected Rust unit
//! (M151 T97m): the Rust binary bash would exec, with
//! `TMUX_AGENTS_RUST_DIR` set to the script directory. A unit that is not
//! selected keeps the launcher path, which runs its Python or awk module.

use std::env;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;

/// The first line of `${XDG_CONFIG_HOME:-$HOME/.config}/tmux-agents/rust`.
fn saved() -> String {
    let config = env::var_os("XDG_CONFIG_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(".config"));
    let file = config.join("tmux-agents/rust");
    let text = std::fs::read(&file).ok().filter(|_| file.is_file());
    let text = text.unwrap_or_default();
    configured(&text)
}

fn configured(text: &[u8]) -> String {
    let line = text.split(|&b| b == b'\n').next().unwrap_or_default();
    if line.is_empty() {
        return "all".into();
    }
    String::from_utf8_lossy(line).into_owned()
}

/// `case " $_rust_units " in " all "|*" UNIT "*)`.
fn listed(units: &str, unit: &str) -> bool {
    let padded = format!(" {units} ");
    padded == " all " || padded.contains(&format!(" {unit} "))
}

/// `_rust_units` lists UNIT: `${TMUX_AGENTS_RUST-$_rust_saved}`, as
/// `_rust_selected UNIT` matches it.
pub(crate) fn selected(unit: &str) -> bool {
    let units = match env::var_os("TMUX_AGENTS_RUST") {
        Some(v) => v.to_string_lossy().into_owned(),
        None => saved(),
    };
    listed(&units, unit)
}

/// `$_rust_bin`: `${TMUX_AGENTS_RS:-$_impl_dir/tmux-agents-rs}`.
fn rust_bin() -> PathBuf {
    let bin = env::var_os("TMUX_AGENTS_RS").filter(|b| !b.is_empty());
    bin.map_or_else(
        || crate::fallback::bin_dir().join("tmux-agents-rs"),
        PathBuf::from,
    )
}

/// `_rust_selected UNIT`: listed and executable. A missing binary under
/// `TMUX_AGENTS_RUST_STRICT=1` exits 1 as bash does. `TMUX_AGENTS_RUST_SKIP`
/// is left to bash, which consumes it.
fn rust_selected(unit: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    if env::var_os("TMUX_AGENTS_RUST_SKIP").is_some() || !selected(unit) {
        return None;
    }
    let bin = rust_bin();
    let meta = bin.metadata().ok();
    if meta.is_some_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0) {
        return Some(bin);
    }
    if env::var_os("TMUX_AGENTS_RUST_STRICT").is_some_and(|v| v == "1") {
        eprintln!("tmux-agents: {unit} requires executable {}", bin.display());
        std::process::exit(1)
    }
    None
}

/// `agents_module UNIT` when UNIT is a selected Rust unit: `$_rust_bin
/// UNIT` with the script directory; `None` keeps the launcher path.
pub(crate) fn rust_module(unit: &str) -> Option<Command> {
    let mut cmd = Command::new(rust_selected(unit)?);
    cmd.arg(unit)
        .env("TMUX_AGENTS_RUST_DIR", crate::fallback::bin_dir())
        .env_remove("TMUX_AGENTS_RUST_SCRIPT");
    Some(cmd)
}

/// `agents_module UNIT` (`_agents_argv`): the selected Rust unit, else its
/// Python or awk module.
pub(crate) fn agents_module(unit: &str) -> Command {
    if let Some(cmd) = rust_module(unit) {
        return cmd;
    }
    let dir = crate::fallback::bin_dir();
    let (program, args): (&str, Vec<OsString>) = match unit {
        "render" => (
            "awk",
            vec!["-f".into(), dir.join("tmux-agents-list.awk").into()],
        ),
        "board-serve" => (
            "python3",
            vec![dir.join("tmux-agents-board-serve.py").into()],
        ),
        "mcp" | "run" | "attach" => {
            let file = dir.join(format!("tmux-agents-{unit}"));
            ("python3", vec!["-S".into(), file.into()])
        }
        "ask-parse" => (
            "python3",
            vec!["-S".into(), dir.join("tmux_agents_ask.py").into()],
        ),
        _ => {
            let file = dir.join(format!("tmux_agents_{unit}.py"));
            ("python3", vec!["-S".into(), file.into()])
        }
    };
    let mut cmd = Command::new(program);
    cmd.args(args)
        .env_remove("TMUX_AGENTS_RUST_SCRIPT")
        .env_remove("TMUX_AGENTS_RUST_DIR");
    cmd
}

/// `/bin/bash SCRIPT` from the script directory, as its launcher's
/// `rust_switch UNIT` would run: `TMUX_AGENTS_RUST_SCRIPT=SCRIPT $_rust_bin
/// UNIT` when UNIT is selected.
pub(crate) fn launcher(unit: &str, script: &str) -> Vec<OsString> {
    let file = crate::fallback::bin_dir().join(script);
    let Some(bin) = rust_selected(unit) else {
        return vec!["/bin/bash".into(), file.into()];
    };
    let mut pin = OsString::from("TMUX_AGENTS_RUST_SCRIPT=");
    pin.push(file);
    vec!["env".into(), pin, bin.into(), unit.into()]
}

#[cfg(test)]
mod tests {
    use super::{configured, listed};

    #[test]
    fn default_and_saved_selection() {
        assert_eq!(configured(b""), "all");
        assert_eq!(configured(b"\nnone"), "all");
        assert_eq!(configured(b"none\nall"), "none");
        assert_eq!(configured(b"core board"), "core board");
    }

    #[test]
    fn all_must_stand_alone_and_units_match_whole_words() {
        assert!(listed("all", "board"));
        assert!(!listed("all core", "board"));
        assert!(listed("core board", "board"));
        assert!(!listed("board-ui", "board"));
        assert!(!listed("", "board"));
    }
}
