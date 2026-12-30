//! `agents_module UNIT` from `bin/impl.sh` for a selected Rust unit
//! (M151 T97m): the Rust binary bash would exec, with
//! `TMUX_AGENTS_RUST_DIR` set to the script directory. A unit that is not
//! selected keeps the launcher path, which runs its Python or awk module.

use std::env;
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
    let line = text.split(|&b| b == b'\n').next().unwrap_or_default();
    String::from_utf8_lossy(line).into_owned()
}

/// `case " $_rust_units " in " all "|*" UNIT "*)`.
fn listed(units: &str, unit: &str) -> bool {
    let padded = format!(" {units} ");
    padded == " all " || padded.contains(&format!(" {unit} "))
}

/// `_rust_selected UNIT`. `TMUX_AGENTS_RUST_SKIP` is left to bash, which
/// consumes it.
fn selected(unit: &str) -> Option<bool> {
    if env::var_os("TMUX_AGENTS_RUST_SKIP").is_some() {
        return None;
    }
    let units = match env::var_os("TMUX_AGENTS_RUST") {
        Some(v) => v.to_string_lossy().into_owned(),
        None => saved(),
    };
    Some(listed(&units, unit))
}

/// `agents_module UNIT` when UNIT is a selected Rust unit: `$_rust_bin
/// UNIT` with the script directory; `None` keeps the launcher path.
pub(crate) fn rust_module(unit: &str) -> Option<Command> {
    if !selected(unit)? {
        return None;
    }
    let here = crate::fallback::bin_dir();
    let bin = env::var_os("TMUX_AGENTS_RS").filter(|b| !b.is_empty());
    let bin = bin.unwrap_or_else(|| here.join("tmux-agents-rs").into_os_string());
    let mut cmd = Command::new(bin);
    cmd.arg(unit).env("TMUX_AGENTS_RUST_DIR", here);
    Some(cmd)
}

#[cfg(test)]
mod tests {
    use super::listed;

    #[test]
    fn all_must_stand_alone_and_units_match_whole_words() {
        assert!(listed("all", "board"));
        assert!(!listed("all core", "board"));
        assert!(listed("core board", "board"));
        assert!(!listed("board-ui", "board"));
        assert!(!listed("", "board"));
    }
}
