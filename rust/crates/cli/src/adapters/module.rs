//! `agents_module UNIT` from `bin/impl.sh` (M151 T97m, T97s): the Rust
//! binary bash would exec, with `TMUX_AGENTS_RUST_DIR` set to the script
//! directory. [`selected`] still lets a unit decline a mixed selection.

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

/// `$_rust_bin`: `${TMUX_AGENTS_RS:-$_impl_dir/tmux-agents-rs}` when it is
/// an executable file, else this binary. Every module unit is ported, so a
/// missing build or an unselected unit no longer reaches Python or awk.
pub(crate) fn rust_bin() -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let bin = env::var_os("TMUX_AGENTS_RS").filter(|b| !b.is_empty());
    let bin = bin.map_or_else(
        || crate::fallback::bin_dir().join("tmux-agents-rs"),
        PathBuf::from,
    );
    let meta = bin.metadata().ok();
    if meta.is_some_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0) {
        return bin;
    }
    ta_core::exe::current()
}

/// `agents_module UNIT` (`_agents_argv`): `$_rust_bin UNIT` with the script
/// directory passed, as bash runs a selected unit.
pub(crate) fn agents_module(unit: &str) -> Command {
    let mut cmd = Command::new(rust_bin());
    cmd.arg(unit)
        .env("TMUX_AGENTS_RUST_DIR", crate::fallback::bin_dir())
        .env_remove("TMUX_AGENTS_RUST_SCRIPT");
    cmd
}

/// `"$here/SCRIPT"` as words for a line tmux runs later: the script while
/// `bin/` ships it, else this binary's UNIT.
pub(crate) fn launcher(unit: &str, script: &str) -> Vec<OsString> {
    ta_core::exe::words(&crate::fallback::bin_dir(), script, &[unit])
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
