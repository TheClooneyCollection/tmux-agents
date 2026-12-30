//! Chain roles: `chain_role_env`, `chain_role_canon`, `chain_options_parse`,
//! `chain_roles_resolve`, `chain_roles_print` and the data half of
//! `load_codex_preferences`.
//!
//! A role's agent comes from an explicit flag, then
//! `TMUX_AGENTS_CHAIN_<ROLE>`, then `@tmux_agents_chain_<role>`, then the
//! built-in default. Errors are the `die` messages, without the program name.

use crate::json::{self, Value};
use crate::settings::Settings;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;

pub const ROLES: [&str; 7] = [
    "main",
    "designer",
    "interface",
    "worker",
    "reviewer",
    "runner",
    "researcher",
];

pub const ENV_ROLES: [&str; 7] = [
    "MAIN",
    "DESIGNER",
    "SECONDARY",
    "WORKER",
    "REVIEWER",
    "RUNNER",
    "RESEARCHER",
];

/// `chain_role_env`: the environment variable naming a role's agent.
pub fn role_env(role: &str) -> String {
    let key = match role {
        "interface" | "secondary" => "SECONDARY".to_string(),
        _ => role.to_ascii_uppercase(),
    };
    format!("TMUX_AGENTS_CHAIN_{key}")
}

/// `chain_role_canon`: the canonical role, mapping `secondary` to
/// `interface`.
pub fn canon(role: &str) -> Result<&'static str, String> {
    if role == "secondary" {
        return Ok("interface");
    }
    ROLES
        .into_iter()
        .find(|r| *r == role)
        .ok_or_else(|| format!("unknown chain role '{role}'"))
}

/// Per-invocation `--<role> AGENT` overrides from `chain_options_parse`.
pub type Overrides = BTreeMap<&'static str, OsString>;

/// `chain_options_parse`.
pub fn parse_options(args: &[OsString]) -> Result<Overrides, String> {
    let mut overrides = Overrides::new();
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let text = flag.to_string_lossy();
        let role = text
            .strip_prefix("--")
            .and_then(|name| canon(name).ok())
            .ok_or_else(|| format!("unknown chain argument '{text}'"))?;
        if overrides.contains_key(role) {
            return Err(format!("duplicate {text}"));
        }
        match args.next() {
            Some(agent) if !agent.is_empty() => overrides.insert(role, agent.clone()),
            _ => return Err(format!("{text} needs an agent")),
        };
    }
    Ok(overrides)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Explicit,
    Env,
    Option,
    Default,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Explicit => "explicit",
            Source::Env => "env",
            Source::Option => "option",
            Source::Default => "default",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub agent: OsString,
    pub source: Source,
    pub args: OsString,
}

/// The built-in agent and arguments for a canonical role.
pub fn defaults(role: &str) -> (&'static str, &'static str) {
    match role {
        "interface" | "researcher" => ("claude", "--model sonnet"),
        "worker" => ("codex", ""),
        "runner" => ("claude", "--model haiku"),
        _ => ("claude", ""),
    }
}

fn has_line_break(value: &OsStr) -> bool {
    value
        .as_bytes()
        .iter()
        .any(|b| matches!(b, b'\t' | b'\n' | b'\r'))
}

/// `@tmux_agents_chain_<role><suffix>`; the interface falls back to the
/// old secondary option.
fn chain_option<L: FnMut() -> Vec<u8>>(
    settings: &mut Settings<L>,
    role: &str,
    suffix: &str,
) -> OsString {
    let value = settings.option(&format!("@tmux_agents_chain_{role}{suffix}"), "");
    if role == "interface" && value.is_empty() {
        return settings.option(&format!("@tmux_agents_chain_secondary{suffix}"), "");
    }
    value
}

/// The role's args option, else the built-in args when the agent is the default.
fn option_args<L: FnMut() -> Vec<u8>>(
    settings: &mut Settings<L>,
    role: &str,
    agent: &OsStr,
) -> OsString {
    let (default, default_args) = defaults(role);
    let args = chain_option(settings, role, "_args");
    if args.is_empty() && agent == default {
        default_args.into()
    } else {
        args
    }
}

fn check_agent(
    role: &str,
    agent: &OsStr,
    source: Source,
    known: impl Fn(&OsStr) -> bool,
) -> Result<(), String> {
    let shown = agent.to_string_lossy();
    let source_name = source.as_str();
    if !known(agent) {
        return Err(format!("unknown {role} '{shown}' (source: {source_name})"));
    }
    if has_line_break(agent) {
        return Err(format!("invalid {role} '{shown}' (source: {source_name})"));
    }
    Ok(())
}

/// `chain_roles_resolve`: every role (or the given ones) resolved before
/// any is printed. `env` reads the environment after
/// `load_codex_preferences` has applied; `known` is `name_kind_for`
/// succeeding for an agent, profile labels included.
pub fn resolve<L: FnMut() -> Vec<u8>>(
    roles: &[&str],
    overrides: &Overrides,
    env: impl Fn(&str) -> Option<OsString>,
    settings: &mut Settings<L>,
    known: impl Fn(&OsStr) -> bool,
) -> Result<BTreeMap<&'static str, Resolved>, String> {
    let roles = match roles {
        [] | [""] => &ROLES[..],
        _ => roles,
    };
    let mut resolved = BTreeMap::new();
    for role in roles {
        let role = canon(role)?;
        let default = defaults(role).0;
        let env_key = role_env(role);
        let env_value = env(&env_key).filter(|v| !v.is_empty());
        let override_value = overrides.get(role).filter(|v| !v.is_empty());
        let (agent, source) = if let Some(value) = override_value {
            (value.clone(), Source::Explicit)
        } else if let Some(value) = &env_value {
            (value.clone(), Source::Env)
        } else {
            let value = chain_option(settings, role, "");
            if value.is_empty() {
                (default.into(), Source::Default)
            } else {
                (value, Source::Option)
            }
        };
        check_agent(role, &agent, source, &known)?;
        let env_args = env(&format!("{env_key}_ARGS"));
        let mut args = match env_args {
            Some(args) if env_value.is_some() && override_value.is_none() => args,
            _ => option_args(settings, role, &agent),
        };
        if args == "none" {
            args.clear();
        }
        if has_line_break(&args) {
            return Err(format!("invalid {role} args"));
        }
        resolved.insert(
            role,
            Resolved {
                agent,
                source,
                args,
            },
        );
    }
    Ok(resolved)
}

/// `chain_roles_print`: one selected role's agent alone, or
/// `role<TAB>agent[<TAB>args][<TAB>source]` rows. Unresolved roles print
/// empty fields, as unset shell variables do.
pub fn print(
    resolved: &BTreeMap<&'static str, Resolved>,
    selected: &str,
    sources: bool,
    show_args: bool,
) -> Result<Vec<u8>, String> {
    let selected_roles = [selected];
    let roles: &[&str] = if selected.is_empty() {
        &ROLES
    } else {
        &selected_roles
    };
    let mut out = Vec::new();
    for role in roles {
        let role = canon(role)?;
        let entry = resolved.get(role);
        let agent = entry.map(|r| r.agent.as_bytes()).unwrap_or_default();
        if !selected.is_empty() && !sources && !show_args {
            out.extend(agent);
            out.push(b'\n');
            continue;
        }
        out.extend(role.as_bytes());
        out.push(b'\t');
        out.extend(agent);
        if show_args {
            let args = entry.map(|r| r.args.as_bytes()).unwrap_or_default();
            out.push(b'\t');
            out.extend(if args.is_empty() { b"-" } else { args });
        }
        if sources {
            out.push(b'\t');
            out.extend(
                entry
                    .map(|r| r.source.as_str())
                    .unwrap_or_default()
                    .as_bytes(),
            );
        }
        out.push(b'\n');
    }
    Ok(out)
}

/// The fixed role variables, in `load_codex_preferences` order.
pub fn preference_keys() -> Vec<String> {
    ENV_ROLES
        .iter()
        .flat_map(|role| {
            [
                format!("TMUX_AGENTS_CHAIN_{role}"),
                format!("TMUX_AGENTS_CHAIN_{role}_ARGS"),
            ]
        })
        .collect()
}

/// An environment change: `Some` exports the value, `None` unsets.
pub type EnvChange = (String, Option<String>);

/// The data half of `load_codex_preferences`, for a trusted pane on its
/// first call. `snapshot` is the record's `codex_preferences`, `kind` its
/// `kind`. `Ok(None)` changes nothing; otherwise every fixed key is set or
/// unset. A JSON snapshot behaves as the Python reader does: a key that
/// Python could not read as a string fails the whole load.
pub fn codex_preferences(snapshot: &str, kind: &str) -> Result<Option<Vec<EnvChange>>, String> {
    let keys = preference_keys();
    if snapshot.is_empty() {
        if kind == "claude" {
            return Ok(None);
        }
        // A pinned legacy Codex must not borrow a shared daemon's role rows.
        return Ok(Some(keys.into_iter().map(|k| (k, None)).collect()));
    }
    let invalid = || "invalid Codex launch preferences".to_string();
    let prefs = json::parse(snapshot).ok_or_else(invalid)?;
    let mut changes = Vec::with_capacity(keys.len());
    for key in keys {
        // `key in prefs`, then `"=" + prefs[key]`.
        let value = match &prefs {
            Value::Object(pairs) => match pairs.iter().rev().find(|(k, _)| *k == key) {
                Some((_, Value::String(s))) if !s.contains('\0') => Some(s.clone()),
                Some(_) => return Err(invalid()),
                None => None,
            },
            Value::Array(items) if items.contains(&Value::String(key.clone())) => {
                return Err(invalid())
            }
            Value::Array(_) => None,
            Value::String(s) if s.contains(&key) => return Err(invalid()),
            Value::String(_) => None,
            _ => return Err(invalid()),
        };
        changes.push((key, value));
    }
    Ok(Some(changes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(s: &str) -> OsString {
        OsString::from(s)
    }

    fn settings(rows: &[(&str, &str)]) -> Settings<impl FnMut() -> Vec<u8>> {
        let mut raw = Vec::new();
        for (key, value) in rows {
            raw.extend(format!("@tmux_agents_{key} \"{value}\"\n").bytes());
        }
        Settings::new(move || raw.clone())
    }

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |key| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| os(v))
    }

    fn known(agent: &OsStr) -> bool {
        ["claude", "codex", "extra", "account"].contains(&agent.to_str().unwrap_or(""))
    }

    fn one(
        role: &str,
        overrides: &Overrides,
        vars: &'static [(&'static str, &'static str)],
        rows: &[(&str, &str)],
    ) -> Result<Resolved, String> {
        let resolved = resolve(&[role], overrides, env(vars), &mut settings(rows), known)?;
        Ok(resolved[canon(role).unwrap()].clone())
    }

    fn row(agent: &str, source: Source, args: &str) -> Resolved {
        Resolved {
            agent: os(agent),
            source,
            args: os(args),
        }
    }

    // role.sh: "unknown chain role", "The legacy alias is canonicalized",
    // "Every documented role is accepted on an unassigned pane".

    #[test]
    fn role_unknown_chain_role() {
        assert_eq!(canon("bogus").unwrap_err(), "unknown chain role 'bogus'");
        assert_eq!(canon("").unwrap_err(), "unknown chain role ''");
        assert_eq!(canon("Main").unwrap_err(), "unknown chain role 'Main'");
    }

    #[test]
    fn role_legacy_alias_is_canonicalized() {
        assert_eq!(canon("secondary"), Ok("interface"));
        assert_eq!(role_env("secondary"), "TMUX_AGENTS_CHAIN_SECONDARY");
        assert_eq!(role_env("interface"), "TMUX_AGENTS_CHAIN_SECONDARY");
    }

    #[test]
    fn role_every_documented_role_is_accepted() {
        for role in [
            "main",
            "designer",
            "worker",
            "reviewer",
            "runner",
            "researcher",
        ] {
            assert_eq!(canon(role), Ok(role));
            assert_eq!(
                role_env(role),
                format!("TMUX_AGENTS_CHAIN_{}", role.to_uppercase())
            );
        }
        assert_eq!(preference_keys().len(), 14);
        assert_eq!(preference_keys()[4], "TMUX_AGENTS_CHAIN_SECONDARY");
    }

    // spawn-role.sh resolution cases.

    #[test]
    fn spawn_role_default_resolution() {
        let none = Overrides::new();
        let runner = one("runner", &none, &[], &[]).unwrap();
        assert_eq!(runner, row("claude", Source::Default, "--model haiku"));
        let reviewer = one("reviewer", &none, &[], &[]).unwrap();
        assert_eq!(reviewer, row("claude", Source::Default, ""));
        let worker = one("worker", &none, &[], &[]).unwrap();
        assert_eq!(worker, row("codex", Source::Default, ""));
        for role in ["interface", "researcher"] {
            assert_eq!(one(role, &none, &[], &[]).unwrap().args, "--model sonnet");
        }
    }

    #[test]
    fn spawn_role_secondary_alias_uses_interface_args() {
        let interface = one("secondary", &Overrides::new(), &[], &[]).unwrap();
        assert_eq!(interface, row("claude", Source::Default, "--model sonnet"));
        let rows = [
            ("chain_secondary", "codex"),
            ("chain_secondary_args", "-m x"),
        ];
        let interface = one("interface", &Overrides::new(), &[], &rows).unwrap();
        assert_eq!(interface, row("codex", Source::Option, "-m x"));
        // The canonical option beats the legacy one.
        let rows = [("chain_interface", "claude"), ("chain_secondary", "codex")];
        let interface = one("interface", &Overrides::new(), &[], &rows).unwrap();
        assert_eq!(interface, row("claude", Source::Option, "--model sonnet"));
    }

    #[test]
    fn spawn_role_option_selects_agent_and_drops_default_model() {
        let rows = [("chain_runner", "codex")];
        let runner = one("runner", &Overrides::new(), &[], &rows).unwrap();
        assert_eq!(runner, row("codex", Source::Option, ""));
        let rows = [
            ("chain_runner", "codex"),
            ("chain_runner_args", "--model option-model"),
        ];
        let runner = one("runner", &Overrides::new(), &[], &rows).unwrap();
        assert_eq!(runner.args, "--model option-model");
        // Naming the default agent keeps its default model.
        let rows = [("chain_runner", "claude")];
        let runner = one("runner", &Overrides::new(), &[], &rows).unwrap();
        assert_eq!(runner, row("claude", Source::Option, "--model haiku"));
    }

    #[test]
    fn spawn_role_snapshot_args_beat_changed_option() {
        const VARS: &[(&str, &str)] = &[
            ("TMUX_AGENTS_CHAIN_RUNNER", "claude"),
            ("TMUX_AGENTS_CHAIN_RUNNER_ARGS", "--model snapshot"),
        ];
        let rows = [
            ("chain_runner", "codex"),
            ("chain_runner_args", "--model option"),
        ];
        let runner = one("runner", &Overrides::new(), VARS, &rows).unwrap();
        assert_eq!(runner, row("claude", Source::Env, "--model snapshot"));
    }

    #[test]
    fn spawn_role_empty_snapshot_args_suppress_option_and_default() {
        const VARS: &[(&str, &str)] = &[
            ("TMUX_AGENTS_CHAIN_RUNNER", "claude"),
            ("TMUX_AGENTS_CHAIN_RUNNER_ARGS", ""),
        ];
        let rows = [("chain_runner_args", "--model option")];
        let runner = one("runner", &Overrides::new(), VARS, &rows).unwrap();
        assert_eq!(runner, row("claude", Source::Env, ""));
        // Arguments without their agent variable fall through to the option.
        const ARGS_ONLY: &[(&str, &str)] = &[("TMUX_AGENTS_CHAIN_RUNNER_ARGS", "--model env")];
        let runner = one("runner", &Overrides::new(), ARGS_ONLY, &rows).unwrap();
        assert_eq!(runner, row("claude", Source::Default, "--model option"));
    }

    #[test]
    fn spawn_role_explicit_override_wins_and_ignores_env_args() {
        const VARS: &[(&str, &str)] = &[
            ("TMUX_AGENTS_CHAIN_RUNNER", "codex"),
            ("TMUX_AGENTS_CHAIN_RUNNER_ARGS", "--model env"),
        ];
        let overrides = Overrides::from([("runner", os("claude"))]);
        let runner = one("runner", &overrides, VARS, &[]).unwrap();
        assert_eq!(runner, row("claude", Source::Explicit, "--model haiku"));
    }

    #[test]
    fn spawn_role_none_clears_args() {
        let rows = [("chain_runner_args", "none")];
        let runner = one("runner", &Overrides::new(), &[], &rows).unwrap();
        assert_eq!(runner.args, "");
    }

    // missing-role.sh: "configured role arguments used" and the profile
    // shorthand "profile role args passed".

    #[test]
    fn missing_role_configured_role_arguments_used() {
        let rows = [
            ("chain_main", "codex"),
            ("chain_main_args", "--model role-model"),
        ];
        let main = one("main", &Overrides::new(), &[], &rows).unwrap();
        assert_eq!(main, row("codex", Source::Option, "--model role-model"));
    }

    #[test]
    fn missing_role_profile_role_args_passed() {
        const VARS: &[(&str, &str)] = &[
            ("TMUX_AGENTS_CHAIN_WORKER", "extra"),
            ("TMUX_AGENTS_CHAIN_WORKER_ARGS", "--model env-model"),
        ];
        let worker = one("worker", &Overrides::new(), VARS, &[]).unwrap();
        assert_eq!(worker, row("extra", Source::Env, "--model env-model"));
    }

    #[test]
    fn chain_roles_reject_unknown_and_invalid_agents() {
        let rows = [("chain_main", "nope")];
        let err = one("main", &Overrides::new(), &[], &rows).unwrap_err();
        assert_eq!(err, "unknown main 'nope' (source: option)");
        const VARS: &[(&str, &str)] = &[("TMUX_AGENTS_CHAIN_WORKER", "nope")];
        let err = one("worker", &Overrides::new(), VARS, &[]).unwrap_err();
        assert_eq!(err, "unknown worker 'nope' (source: env)");
        let known_tab = |_: &OsStr| true;
        let overrides = Overrides::from([("main", os("a\tb"))]);
        let err = resolve(
            &["main"],
            &overrides,
            env(&[]),
            &mut settings(&[]),
            known_tab,
        );
        assert_eq!(err.unwrap_err(), "invalid main 'a\tb' (source: explicit)");
        let rows = [("chain_main_args", "a\\tb")];
        let err = one("main", &Overrides::new(), &[], &rows).unwrap_err();
        assert_eq!(err, "invalid main args");
        let err = one("boss", &Overrides::new(), &[], &[]).unwrap_err();
        assert_eq!(err, "unknown chain role 'boss'");
    }

    #[test]
    fn chain_roles_resolve_all_before_printing() {
        let all = |roles: &[&str]| {
            resolve(
                roles,
                &Overrides::new(),
                env(&[]),
                &mut settings(&[]),
                known,
            )
            .unwrap()
        };
        assert_eq!(all(&[]).len(), 7);
        assert_eq!(all(&[""]).len(), 7);
        // One bad role fails the whole set.
        let rows = [("chain_runner", "nope")];
        let err = resolve(
            &[],
            &Overrides::new(),
            env(&[]),
            &mut settings(&rows),
            known,
        );
        assert!(err.is_err());
    }

    #[test]
    fn chain_options_parse_flags() {
        let args = |list: &[&str]| list.iter().map(|s| os(s)).collect::<Vec<_>>();
        let parsed = parse_options(&args(&["--secondary", "codex", "--main", "claude"])).unwrap();
        assert_eq!(parsed["interface"], "codex");
        assert_eq!(parsed["main"], "claude");
        let err = parse_options(&args(&["--secondary", "a", "--interface", "b"]));
        assert_eq!(err.unwrap_err(), "duplicate --interface");
        assert_eq!(
            parse_options(&args(&["--worker"])).unwrap_err(),
            "--worker needs an agent"
        );
        assert_eq!(
            parse_options(&args(&["--worker", ""])).unwrap_err(),
            "--worker needs an agent"
        );
        for bad in ["--bogus", "main", "-main", "--"] {
            assert_eq!(
                parse_options(&args(&[bad, "x"])).unwrap_err(),
                format!("unknown chain argument '{bad}'")
            );
        }
        assert!(parse_options(&[]).unwrap().is_empty());
    }

    #[test]
    fn chain_roles_print_forms() {
        let mut resolved = BTreeMap::new();
        resolved.insert("main", row("codex", Source::Option, ""));
        resolved.insert("runner", row("claude", Source::Default, "--model haiku"));
        assert_eq!(print(&resolved, "main", false, false).unwrap(), b"codex\n");
        assert_eq!(
            print(&resolved, "main", true, false).unwrap(),
            b"main\tcodex\toption\n"
        );
        assert_eq!(
            print(&resolved, "runner", true, true).unwrap(),
            b"runner\tclaude\t--model haiku\tdefault\n"
        );
        assert_eq!(
            print(&resolved, "main", false, true).unwrap(),
            b"main\tcodex\t-\n"
        );
        let all = String::from_utf8(print(&resolved, "", false, false).unwrap()).unwrap();
        assert_eq!(all.lines().count(), 7);
        assert!(all.starts_with("main\tcodex\ndesigner\t\n"));
        assert_eq!(print(&resolved, "secondary", false, false).unwrap(), b"\n");
        assert_eq!(
            print(&resolved, "boss", false, false).unwrap_err(),
            "unknown chain role 'boss'"
        );
    }

    #[test]
    fn codex_preferences_snapshot() {
        // No snapshot: Claude keeps its environment, a pinned Codex drops all.
        assert_eq!(codex_preferences("", "claude"), Ok(None));
        let cleared = codex_preferences("", "codex").unwrap().unwrap();
        assert_eq!(cleared.len(), 14);
        assert!(cleared.iter().all(|(_, v)| v.is_none()));
        let changes = codex_preferences(
            r#"{"TMUX_AGENTS_CHAIN_RUNNER":"claude","TMUX_AGENTS_CHAIN_RUNNER_ARGS":"","other":1}"#,
            "codex",
        )
        .unwrap()
        .unwrap();
        let get = |key: &str| changes.iter().find(|(k, _)| k == key).unwrap().1.clone();
        assert_eq!(get("TMUX_AGENTS_CHAIN_RUNNER"), Some("claude".into()));
        assert_eq!(get("TMUX_AGENTS_CHAIN_RUNNER_ARGS"), Some(String::new()));
        assert_eq!(get("TMUX_AGENTS_CHAIN_MAIN"), None);
        // Duplicate keys: the last wins, as in json.loads.
        let dup = r#"{"TMUX_AGENTS_CHAIN_MAIN":1,"TMUX_AGENTS_CHAIN_MAIN":"codex"}"#;
        let changes = codex_preferences(dup, "codex").unwrap().unwrap();
        assert_eq!(changes[0].1, Some("codex".into()));
        for bad in [
            "{",
            r#"{"TMUX_AGENTS_CHAIN_MAIN":1}"#,
            r#"{"TMUX_AGENTS_CHAIN_MAIN":"a\u0000b"}"#,
            r#"["TMUX_AGENTS_CHAIN_MAIN"]"#,
            r#""xTMUX_AGENTS_CHAIN_MAINx""#,
            "1",
            "null",
        ] {
            assert_eq!(
                codex_preferences(bad, "codex").unwrap_err(),
                "invalid Codex launch preferences",
                "{bad}"
            );
        }
        assert!(codex_preferences("[]", "codex")
            .unwrap()
            .unwrap()
            .iter()
            .all(|(_, v)| v.is_none()));
        assert!(codex_preferences(r#""x""#, "codex").is_ok());
    }
}
