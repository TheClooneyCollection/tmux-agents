//! Keep mixed selections on the launcher path. Selected modules run the
//! same binary as the parent, with the script directory passed explicitly.
use super::*;
use std::path::PathBuf;

pub(in crate::cmd::agents) fn selected(unit: &str) -> bool {
    let units = env::var("TMUX_AGENTS_RUST").unwrap_or_else(|_| {
        let config = env::var_os("XDG_CONFIG_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(".config")
            });
        std::fs::read_to_string(config.join("tmux-agents/rust"))
            .unwrap_or_default()
            .split('\n')
            .next()
            .unwrap_or_default()
            .into()
    });
    units == "all" || units.split(' ').any(|name| name == unit)
}

pub(in crate::cmd::agents) fn command(unit: &str) -> Command {
    let mut cmd = Command::new(env::current_exe().expect("resolve tmux-agents-rs"));
    cmd.arg(unit)
        .env_remove("TMUX_AGENTS_RUST_SCRIPT")
        .env("TMUX_AGENTS_RUST_DIR", here());
    cmd
}

pub(super) fn capture(cmd: &mut Command) -> Result<String> {
    let out = cmd
        .stderr(Stdio::inherit())
        .output()
        .map_err(|_| Error::Fail)?;
    if !out.status.success() {
        return Err(Error::Fail);
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .trim_end_matches('\n')
        .into())
}
