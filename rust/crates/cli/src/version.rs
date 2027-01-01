//! The version `--version` prints: the workspace version in rust/Cargo.toml,
//! plus the commit build.rs embedded when it knew one, as
//! `4.0.0-dev (abc1234)`.
use std::sync::OnceLock;

/// The workspace version, the single version source.
pub const RELEASE: &str = env!("CARGO_PKG_VERSION");

fn compose(release: &str, commit: &str) -> String {
    if commit.is_empty() {
        release.to_owned()
    } else {
        format!("{release} ({commit})")
    }
}

pub fn text() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| compose(RELEASE, env!("TMUX_AGENTS_COMMIT")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_and_commit() {
        assert_eq!(compose("4.0.0-dev", "abc1234"), "4.0.0-dev (abc1234)");
        assert_eq!(compose("4.0.0-dev", ""), "4.0.0-dev");
        assert!(text().starts_with(RELEASE));
        assert!(RELEASE.chars().next().is_some_and(|c| c.is_ascii_digit()));
    }
}
