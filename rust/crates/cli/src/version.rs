//! The version `--version` prints: the newest CHANGELOG release, plus the
//! commit build.rs embedded when it knew one, as `3.0.0 (abc1234)`.
use std::sync::OnceLock;

fn release() -> &'static str {
    include_str!("../../../../CHANGELOG.md")
        .lines()
        .find_map(|line| line.strip_prefix("## v")?.split_whitespace().next())
        .unwrap_or("unknown")
}

fn compose(release: &str, commit: &str) -> String {
    if commit.is_empty() {
        release.to_owned()
    } else {
        format!("{release} ({commit})")
    }
}

pub fn text() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| compose(release(), env!("TMUX_AGENTS_COMMIT")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_and_commit() {
        assert_eq!(compose("3.0.0", "abc1234"), "3.0.0 (abc1234)");
        assert_eq!(compose("3.0.0", ""), "3.0.0");
        assert!(text().starts_with(release()));
        assert!(release().chars().next().is_some_and(|c| c.is_ascii_digit()));
    }
}
