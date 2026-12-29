//! Agent name rules (`bin/lib.sh` `valid_name`, `sanitize_name`,
//! `suggest_name`, `name_for`, `unique_name`, `format_given_name`,
//! `is_target`, `name_kind_for`).
//!
//! Every function is pure: callers pass the live names, the home directory
//! and lookups such as "is this a Codex profile" as data. Nothing here
//! talks to tmux or reads settings.

use std::fmt;

/// Characters a name may hold: `A-Za-z0-9._~-`.
fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '~' | '-')
}

/// `valid_name`: non-empty and only `A-Za-z0-9._~-`.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(name_char)
}

/// `sanitize_name`: replace every character a name can't hold with `-`.
///
/// One `-` per byte, as `LC_ALL=C tr -c` does: `é` becomes `--`.
pub fn sanitize_name(name: &str) -> String {
    name.bytes()
        .map(|b| {
            let c = char::from(b);
            if b.is_ascii() && name_char(c) {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// `basename` as `$(basename "$dir")` sees it: trailing slashes dropped,
/// `/` for a path of only slashes, trailing newlines stripped by `$(...)`.
fn basename(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    let base = if trimmed.is_empty() {
        if path.is_empty() {
            ""
        } else {
            "/"
        }
    } else {
        match trimmed.rfind('/') {
            Some(i) => &trimmed[i + 1..],
            None => trimmed,
        }
    };
    base.trim_end_matches('\n')
}

/// Commands that are shells contribute no prefix: the agent hasn't started.
fn is_shell(cmd: &str) -> bool {
    matches!(
        cmd,
        "bash" | "zsh" | "fish" | "sh" | "dash" | "ksh" | "tcsh" | "nu" | ""
    )
}

/// The `<kind>-<dir>` (or `<dir>` for a shell) base of `name_for`.
fn name_base(cmd: &str, dir: &str, home: &str) -> String {
    let dir = if dir == home {
        "~".to_string()
    } else {
        sanitize_name(basename(dir))
    };
    if is_shell(cmd) {
        dir
    } else {
        format!("{}-{}", sanitize_name(cmd), dir)
    }
}

/// `name_for`: `<kind>-<dir>-<N>` for command `cmd` in directory `dir`.
///
/// `dir` becomes `~` when it equals `home`, else its sanitised basename.
/// `N` is one past the highest number any of `taken` (the live `@agent`
/// names plus suggestions not yet applied) already uses with that base.
pub fn name_for<S: AsRef<str>>(cmd: &str, dir: &str, home: &str, taken: &[S]) -> String {
    let base = name_base(cmd, dir, home);
    let prefix = format!("{base}-");
    // awk compares the suffixes as numbers (doubles) and prints `m + 0`.
    let mut max = 0f64;
    for name in taken {
        if let Some(n) = name.as_ref().strip_prefix(&prefix) {
            if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) {
                let n: f64 = n.parse().unwrap_or(0.0);
                if n > max {
                    max = n;
                }
            }
        }
    }
    format!("{base}-{}", (max as i64).saturating_add(1))
}

/// `suggest_name`: `name_for` with a pane's naming kind and current path.
/// The caller resolves the kind (`pane_name_kind`) and path from tmux.
pub fn suggest_name<S: AsRef<str>>(kind: &str, pane_path: &str, home: &str, taken: &[S]) -> String {
    name_for(kind, pane_path, home, taken)
}

/// `unique_name`: `base`, or `base-2`, `base-3`... whichever no live pane
/// holds. `live` answers whether a pane already holds a name.
pub fn unique_name(base: &str, live: impl Fn(&str) -> bool) -> String {
    let mut name = base.to_string();
    let mut n = 1u64;
    while live(&name) {
        n += 1;
        name = format!("{base}-{n}");
    }
    name
}

/// Why `format_given_name` refused a name. `Display` gives the bash `die`
/// text without the program prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameError {
    /// Exact mode and the name holds a character names can't hold.
    InvalidName(String),
    /// The name format setting is neither `exact` nor `prefixed`.
    InvalidFormat(String),
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NameError::InvalidName(name) => write!(
                f,
                "invalid name '{name}' (use letters, digits, . _ ~ and -)"
            ),
            NameError::InvalidFormat(format) => {
                write!(f, "invalid name format '{format}' (use exact or prefixed)")
            }
        }
    }
}

impl std::error::Error for NameError {}

/// `format_given_name`: format a supplied name without a collision suffix.
///
/// `exact` is `--exact`, which wins over `format`: the resolved
/// `TMUX_AGENTS_NAME_FORMAT` / `@tmux_agents_name_format` setting, `None`
/// when unset. Unset or empty means `prefixed`. Exact mode validates
/// without sanitising; prefixed mode sanitises and adds the `<kind>-<dir>-`
/// prefix unless the name already starts with it.
pub fn format_given_name(
    kind: &str,
    dir: &str,
    home: &str,
    given: &str,
    exact: bool,
    format: Option<&str>,
) -> Result<String, NameError> {
    let format = if exact {
        "exact"
    } else {
        match format {
            None | Some("") => "prefixed",
            Some(f) => f,
        }
    };
    match format {
        "exact" => {
            if valid_name(given) {
                Ok(given.to_string())
            } else {
                Err(NameError::InvalidName(given.to_string()))
            }
        }
        "prefixed" => {
            let given = sanitize_name(given);
            let prefix = format!("{}-", name_base(kind, dir, home));
            if given.starts_with(&prefix) {
                Ok(given)
            } else {
                Ok(format!("{prefix}{given}"))
            }
        }
        other => Err(NameError::InvalidFormat(other.to_string())),
    }
}

/// `is_target`: a pane id or numeric tmux target, `%12`, `2`, `2.1`,
/// `work:2`, `work:2.1`. Session names may hold anything but `:`.
/// Only these are passed to tmux; names never fall through to its loose
/// target matching.
pub fn is_target(s: &str) -> bool {
    fn digits(s: &str) -> bool {
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
    }
    if let Some(id) = s.strip_prefix('%') {
        return digits(id);
    }
    let rest = match s.find(':') {
        Some(0) => return false,
        Some(i) => &s[i + 1..],
        None => s,
    };
    match rest.split_once('.') {
        Some((window, pane)) => digits(window) && digits(pane),
        None => digits(rest),
    }
}

/// `name_kind_for`: the naming prefix for an agent kind.
///
/// `claude` and `codex` name themselves. Any other kind is `codex` when it
/// is a configured Codex profile (`is_codex_profile`, checked first to keep
/// profile priority), itself when it is an agent executable
/// (`is_executable`, the `agent_executable` lookup), else unknown (`None`).
pub fn name_kind_for(
    kind: &str,
    is_codex_profile: impl FnOnce(&str) -> bool,
    is_executable: impl FnOnce(&str) -> bool,
) -> Option<String> {
    match kind {
        "claude" | "codex" => Some(kind.to_string()),
        "" => None,
        _ if is_codex_profile(kind) => Some("codex".to_string()),
        _ if is_executable(kind) => Some(kind.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/home/user";
    const PROJECT: &str = "/tmp/state/project";
    const NONE: &[&str] = &[];

    /// The spawn path: format the given name, then add a unique suffix.
    fn spawn_name(
        kind: &str,
        given: &str,
        exact: bool,
        format: Option<&str>,
        live: &[&str],
    ) -> Result<String, NameError> {
        let name = format_given_name(kind, PROJECT, HOME, given, exact, format)?;
        Ok(unique_name(&name, |n| live.contains(&n)))
    }

    fn prefixed(kind: &str, given: &str) -> String {
        spawn_name(kind, given, false, None, &[]).unwrap()
    }

    // names.sh

    #[test]
    fn names_a_closed_agents_name_fails() {
        assert!(!is_target("blog.example.io-1"));
        assert!(!is_target("blog.example.io"));
    }

    #[test]
    fn names_a_name_with_dots_still_works() {
        assert!(valid_name("claude-blog.example.io-1"));
        assert!(!is_target("claude-blog.example.io-1"));
    }

    #[test]
    fn names_a_pane_id_works() {
        assert!(is_target("%1"));
        assert!(is_target("%12"));
        assert!(!is_target("%"));
        assert!(!is_target("%1a"));
        assert!(!is_target("%1.0"));
    }

    #[test]
    fn names_session_window_pane_works() {
        assert!(is_target("work:1.0"));
        assert!(is_target("work:2"));
        assert!(is_target("my session:2.1"));
        assert!(is_target("a.b:2"));
        assert!(!is_target(":2"));
        assert!(!is_target("work:"));
        assert!(!is_target("work:1."));
        assert!(!is_target("work:1.0.0"));
        assert!(!is_target("a:b:2"));
        assert!(!is_target("work:x"));
    }

    #[test]
    fn names_a_window_number_works_connect() {
        assert!(is_target("1"));
        assert!(is_target("2.1"));
        assert!(!is_target(""));
        assert!(!is_target("1x"));
        assert!(!is_target(".1"));
    }

    #[test]
    fn names_as_retains_exact_name_semantics() {
        assert_eq!(
            format_given_name("claude", PROJECT, HOME, "renamed", true, None).unwrap(),
            "renamed"
        );
    }

    // spawn-names.sh

    #[test]
    fn spawn_names_claude_project_review() {
        assert_eq!(prefixed("claude", "review"), "claude-project-review");
    }

    #[test]
    fn spawn_names_codex_project_build() {
        assert_eq!(prefixed("codex", "build"), "codex-project-build");
    }

    #[test]
    fn spawn_names_profile_names_as_codex() {
        let kind = name_kind_for("extra", |k| k == "extra", |_| false).unwrap();
        assert_eq!(kind, "codex");
        assert_eq!(prefixed(&kind, "profile"), "codex-project-profile");
    }

    #[test]
    fn spawn_names_codex_project_1() {
        let kind = name_kind_for("extra", |k| k == "extra", |_| false).unwrap();
        assert_eq!(name_for(&kind, PROJECT, HOME, NONE), "codex-project-1");
    }

    #[test]
    fn spawn_names_codex_project_existing() {
        assert_eq!(
            prefixed("codex", "codex-project-existing"),
            "codex-project-existing"
        );
    }

    #[test]
    fn spawn_names_codex_project_build_2_and_3() {
        let live = ["codex-project-build"];
        assert_eq!(
            spawn_name("codex", "build", false, None, &live).unwrap(),
            "codex-project-build-2"
        );
        let live = ["codex-project-build", "codex-project-build-2"];
        assert_eq!(
            spawn_name("codex", "build", false, None, &live).unwrap(),
            "codex-project-build-3"
        );
    }

    #[test]
    fn spawn_names_codex_project_auth_review() {
        assert_eq!(
            prefixed("codex", "Auth Review"),
            "codex-project-Auth-Review"
        );
    }

    #[test]
    fn spawn_names_exact_refuses_spaces_rather_than_sanitising() {
        let err = spawn_name("codex", "Auth Review", true, None, &[]).unwrap_err();
        assert_eq!(err, NameError::InvalidName("Auth Review".into()));
        assert_eq!(
            err.to_string(),
            "invalid name 'Auth Review' (use letters, digits, . _ ~ and -)"
        );
    }

    #[test]
    fn spawn_names_raw_and_raw_2() {
        assert_eq!(spawn_name("codex", "raw", true, None, &[]).unwrap(), "raw");
        assert_eq!(
            spawn_name("codex", "raw", true, None, &["raw"]).unwrap(),
            "raw-2"
        );
    }

    #[test]
    fn spawn_names_claude_home_home() {
        assert_eq!(
            format_given_name("claude", HOME, HOME, "home", false, None).unwrap(),
            "claude-~-home"
        );
    }

    #[test]
    fn spawn_names_automatic_names_retain_their_format_even_with_exact_preference() {
        let live = ["codex-project-1", "codex-project-build", "raw"];
        assert_eq!(name_for("codex", PROJECT, HOME, &live), "codex-project-2");
    }

    #[test]
    fn spawn_names_exact_requires_a_given_name() {
        assert!(format_given_name("codex", PROJECT, HOME, "", true, None).is_err());
    }

    // spawn-name-settings.sh

    #[test]
    fn spawn_name_settings_option_exact() {
        assert_eq!(
            spawn_name("claude", "option-exact", false, Some("exact"), &[]).unwrap(),
            "option-exact"
        );
    }

    #[test]
    fn spawn_name_settings_env_prefixed() {
        assert_eq!(
            spawn_name("codex", "env-prefixed", false, Some("prefixed"), &[]).unwrap(),
            "codex-project-env-prefixed"
        );
    }

    #[test]
    fn spawn_name_settings_flag_wins() {
        assert_eq!(
            spawn_name("claude", "flag-wins", true, Some("prefixed"), &[]).unwrap(),
            "flag-wins"
        );
    }

    #[test]
    fn spawn_name_settings_default_is_prefixed() {
        assert_eq!(
            spawn_name("codex", "default", false, None, &[]).unwrap(),
            "codex-project-default"
        );
        assert_eq!(
            spawn_name("codex", "default", false, Some(""), &[]).unwrap(),
            "codex-project-default"
        );
    }

    #[test]
    fn spawn_name_settings_mission_ids_precede_the_role_and_suffixes_stay_last() {
        assert_eq!(prefixed("codex", "m1-worker"), "codex-project-m1-worker");
        let live = ["codex-project-m1-worker"];
        assert_eq!(
            spawn_name("codex", "m1-worker", false, None, &live).unwrap(),
            "codex-project-m1-worker-2"
        );
        let live = ["codex-project-m1-worker", "codex-project-m1-worker-2"];
        assert_eq!(
            spawn_name("codex", "m1-worker", false, None, &live).unwrap(),
            "codex-project-m1-worker-3"
        );
    }

    // rename.sh

    #[test]
    fn rename_bad_name_exact_is_rejected() {
        assert!(format_given_name("claude", PROJECT, HOME, "bad name", true, None).is_err());
    }

    #[test]
    fn rename_short_name_gets_the_prefix() {
        assert_eq!(prefixed("codex", "short"), "codex-project-short");
    }

    #[test]
    fn rename_auth_review_is_sanitised() {
        assert_eq!(
            format_given_name("codex", PROJECT, HOME, "Auth Review", false, None).unwrap(),
            "codex-project-Auth-Review"
        );
    }

    #[test]
    fn rename_full_prefixed_name_is_kept() {
        assert_eq!(
            prefixed("codex", "codex-project-full"),
            "codex-project-full"
        );
    }

    #[test]
    fn rename_invalid_format_with_exact_passes() {
        assert_eq!(
            format_given_name("codex", PROJECT, HOME, "kid", true, Some("invalid")).unwrap(),
            "kid"
        );
    }

    #[test]
    fn rename_invalid_format_without_exact_is_rejected() {
        let err =
            format_given_name("codex", PROJECT, HOME, "no", false, Some("invalid")).unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid name format 'invalid' (use exact or prefixed)"
        );
    }

    #[test]
    fn rename_format_given_name_codex_home_main() {
        assert_eq!(
            format_given_name("codex", HOME, HOME, "main", false, None).unwrap(),
            "codex-~-main"
        );
    }

    #[test]
    fn rename_format_given_name_codex_home_codex_main() {
        assert_eq!(
            format_given_name("codex", HOME, HOME, "codex-~-main", false, None).unwrap(),
            "codex-~-main"
        );
    }

    #[test]
    fn rename_format_given_name_bash_home_main() {
        assert_eq!(
            format_given_name("bash", HOME, HOME, "main", false, None).unwrap(),
            "~-main"
        );
    }

    // Rules shared by the suites above.

    #[test]
    fn valid_name_rules() {
        assert!(valid_name("a.b_c~d-E9"));
        assert!(!valid_name(""));
        assert!(!valid_name("a b"));
        assert!(!valid_name("a/b"));
        assert!(!valid_name("é"));
    }

    #[test]
    fn sanitize_name_maps_one_dash_per_byte() {
        assert_eq!(sanitize_name("a b/c"), "a-b-c");
        assert_eq!(sanitize_name("é"), "--");
        assert_eq!(sanitize_name("aé~"), "a--~");
        assert_eq!(sanitize_name(""), "");
    }

    #[test]
    fn name_for_counts_only_numeric_suffixes_of_the_same_base() {
        let taken = [
            "codex-project-3",
            "codex-project-x",
            "codex-project-",
            "codex-project-12a",
            "claude-project-9",
            "codex-project-07",
        ];
        assert_eq!(name_for("codex", PROJECT, HOME, &taken), "codex-project-8");
    }

    #[test]
    fn name_for_shells_contribute_no_prefix() {
        for shell in ["bash", "zsh", "fish", "sh", "dash", "ksh", "tcsh", "nu", ""] {
            assert_eq!(name_for(shell, PROJECT, HOME, NONE), "project-1");
        }
        assert_eq!(name_for("fish", HOME, HOME, NONE), "~-1");
    }

    #[test]
    fn name_for_sanitises_command_and_directory() {
        assert_eq!(
            name_for("my agent", "/tmp/My Project/", HOME, NONE),
            "my-agent-My-Project-1"
        );
        assert_eq!(name_for("codex", "/", HOME, NONE), "codex---1");
        assert_eq!(name_for("codex", "", HOME, NONE), "codex--1");
        assert_eq!(name_for("codex", "/tmp/a\n", HOME, NONE), "codex-a-1");
    }

    #[test]
    fn suggest_name_matches_name_for() {
        let taken = ["claude-project-1"];
        assert_eq!(
            suggest_name("claude", PROJECT, HOME, &taken),
            "claude-project-2"
        );
    }

    #[test]
    fn unique_name_returns_the_base_when_free() {
        assert_eq!(unique_name("free", |_| false), "free");
    }

    #[test]
    fn name_kind_for_rules() {
        assert_eq!(
            name_kind_for("claude", |_| true, |_| false).as_deref(),
            Some("claude")
        );
        assert_eq!(
            name_kind_for("codex", |_| false, |_| false).as_deref(),
            Some("codex")
        );
        assert_eq!(name_kind_for("", |_| true, |_| true), None);
        assert_eq!(
            name_kind_for("work", |_| true, |_| true).as_deref(),
            Some("codex")
        );
        assert_eq!(
            name_kind_for("gemini", |_| false, |_| true).as_deref(),
            Some("gemini")
        );
        assert_eq!(name_kind_for("gone", |_| false, |_| false), None);
    }
}
