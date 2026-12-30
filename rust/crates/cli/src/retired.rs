//! The bash switch's notice (M151 T97w2, D4): `TMUX_AGENTS_RUST` and
//! `tmux-agents rust` have no effect. Removed in the release after the
//! first Rust release.

use std::{env, process::ExitCode};

const NOTICE: &str = "tmux-agents: the bash implementation was removed and every command runs \
in Rust, so TMUX_AGENTS_RUST and `tmux-agents rust` have no effect; \
~/.config/tmux-agents/rust can be deleted.";

/// A `TMUX_AGENTS_RUST` that once selected bash (`none` or a unit list)
/// gets the notice once: the variable is cleared so children stay quiet.
pub fn check_env() {
    let Some(value) = env::var_os("TMUX_AGENTS_RUST") else {
        return;
    };
    env::remove_var("TMUX_AGENTS_RUST");
    if !value.is_empty() && value != "all" {
        eprintln!("{NOTICE}");
    }
}

/// `tmux-agents rust [ANY...]`: the notice, and success.
pub fn rust_command() -> ExitCode {
    println!("{NOTICE}");
    ExitCode::SUCCESS
}
