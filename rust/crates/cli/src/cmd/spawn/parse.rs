//! `bin/tmux-spawn` arguments and the choices made before any pane exists:
//! option parsing and its checks, agent argument encoding, command quoting,
//! the legacy chain snapshot, role selection, naming and the warnings.
//! [`parse`] yields the [`Args`] plan that the create and resume paths run.

use super::super::{arguments::messaging as cli, ask_parse::InputError};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
mod check;
mod encode;
mod naming;
mod select;

pub use encode::*;
pub use naming::*;
pub use select::*;

pub const USAGE: &str = r#"usage: tmux-spawn [AGENT] [options...] [task...]
       tmux-spawn [AGENT] [options] -- ARGS...
       tmux-spawn [AGENT] [--message-file PATH] [options...]
       tmux-spawn [AGENT] [options...] --for OWNER [brief...]
       tmux-spawn [AGENT] [options...] --split PANE [--right | --below] [--size N%]
       tmux-spawn --resume NAME | --resume-id ID [--from ME | --parent NAME]
       tmux-spawn --resume NAME | --resume-id ID --here
       tmux-spawn --list-closed

By default, starts a sub agent in its own window of the project's hidden session
(agents-<project>), names it, connects it to this pane, and hands it
the task (positional text, stdin, or --message-file) as a tmux-ask request. It
replies with tmux-ask --reply when done. The agent defaults to the
same kind and configured Codex profile as the caller, in auto mode
(Claude --permission-mode auto, Codex approvals_reviewer=auto_review). Set @tmux_agents_sub_auto or
TMUX_AGENTS_SUB_AUTO to off to keep the agent's permission defaults.
Other executable command names on PATH are accepted without agent-specific
flags or an initial task; send their first task with tmux-ask at their prompt.
Every word after -- is an agent argument; -- no longer introduces task text.
To combine a task with agent args, supply the task on stdin. Positional task
text also works; it conflicts with non-empty stdin (checked without waiting).
Empty stdin is allowed; stdin-only input must close within two seconds.
Input is read before queue locks; lock waits time out after five seconds.
--message-file remains available for compatibility. A lone
multi-word value after -- warns because it may be old task text; arbitrary
arguments cannot be reliably distinguished from task text.

  --from ME     your own name (needed where $TMUX_PANE is wrong, e.g. Codex)
  --message-file PATH compatibility: read literal text from one regular file (max 1 MiB; no symlinks);
                       conflicts with positional task text; stdin is ignored;
                       only for new agents, not --resume or --list-closed
  -- ARGS...     pass every remaining argument unchanged to the agent, after
                tmux-spawn's own flags; resume without -- reuses saved args,
                -- ARGS replaces them, and bare -- clears them
  --name NAME   short task name, e.g. auth-review, becomes <agent>-<dir>-NAME;
                an existing prefix is kept; clashes add -2, -3...
                profiles use codex as <agent>, home uses ~ as <dir>
                (without --name: <agent>-<dir>-<N>)
  --role ROLE   choose agent, args and default name; see tmux-agents chain-config --args
  --plain       silence the plain-spawn warning inside a chain
  --mission ID  put mission before role name (kind-project-m85-1-role); log spawn
                --name/--exact override; collisions get -2, -3, ...
                tag the agent for the mission; keep its existing owner
                above the helper limit (default 5), warn, log and quietly note main;
                ask main to send follow-ups via mission send for a sub-mission
  --open        open the new agent for the user
  --member      start a long-lived member (top-level callers only); --done keeps it
  --exact       use --name verbatim, without its agent/directory prefix
  --for OWNER   spawn it for OWNER, an agent you're connected to: it becomes
                OWNER's sub agent, connected to OWNER only, and starts without
                a task. OWNER is told, with your brief, and sends the first
                task itself. Depth counts from you plus one, including members.
  --split PANE  open in a visible split of an agent name or pane id
  --right       split left/right (default); the new pane is on the right
  --below       split top/bottom; the new pane is below
  --size N%     new pane share, 1% to 99% (default 50%)
  --resume NAME reopen a closed sub agent with its conversation, in the
                same project in a hidden window, connected to you (or to --parent);
                ambiguous names require --resume-id; live clashes add -2, -3...
  --resume-id ID reopen one exact closed agent identity
  --here        resume in this interactive shell pane; requires a plain or
                returned shell, and restores the saved parent only if it is live
  --list-closed  list resumable identities, names, closed times, parents and projects

Each sub agent's session is recorded (see sessions_dir in lib.sh), so a
closed one can be reopened. Codex records it when its first turn ends.

Given-name format: --exact overrides TMUX_AGENTS_NAME_FORMAT, then the tmux
option @tmux_agents_name_format (exact or prefixed; default prefixed).

Browse agents with tmux-agents (prefix + a).

Settings (environment overrides option):
  accounts: option @tmux_agents_codex_homes, env TMUX_AGENTS_CODEX_HOMES
    PROFILE=CODEX_HOME pairs, e.g. "work=$HOME/.codex-work" (no spaces in paths);
    default none; legacy tmux global environment is the final fallback
  name format: option @tmux_agents_name_format, env TMUX_AGENTS_NAME_FORMAT
    exact or prefixed (default prefixed); --exact wins for one call
  split exit: option @tmux_agents_sub_exit, env TMUX_AGENTS_SUB_EXIT
    shell (default) or keep; new visible splits only, hidden/resumed agents keep panes
  mission helpers: option @tmux_agents_interface_limit (default 5; warning only)
  depth: option @tmux_agents_max_depth, env TMUX_AGENTS_MAX_DEPTH (default 2)
  sessions: option @tmux_agents_session_prefix, env TMUX_AGENTS_PREFIX (agents)
Test hook: TMUX_SPAWN_BIN puts a directory first on the agent's PATH.
"#;

/// Why parsing stopped: `-h` (usage on stdout, 0), an unknown option (usage
/// on stderr, 1), a `die`, a `shift 2` past the end (silent status 1) or a
/// refused `--message-file`.
#[derive(Debug, PartialEq, Eq)]
pub enum Exit {
    Help,
    Usage,
    Die(String),
    Status(u8),
    Input(InputError),
}

fn die<T>(text: impl Into<String>) -> Result<T, Exit> {
    Err(Exit::Die(text.into()))
}

/// What to do with stdin when it is not a terminal (`[ ! -t 0 ]`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Stdin {
    #[default]
    Ignore,
    /// Positional task text: die when a byte is ready (`stdin_has_data`).
    RejectData,
    /// No other source: the task is `read_message_stdin`.
    Read,
}

/// The parsed invocation. `role` is canonical once [`parse`] returns.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Args {
    pub agent: OsString,
    pub name: OsString,
    pub task: OsString,
    pub message_file: OsString,
    pub from: OsString,
    pub resume: OsString,
    pub resume_id: OsString,
    pub parent: OsString,
    pub for_name: OsString,
    pub role: OsString,
    pub mission: OsString,
    pub agent_args: Vec<OsString>,
    pub split_target: OsString,
    pub split_direction: OsString,
    pub split_size: OsString,
    pub list_closed: bool,
    pub here: bool,
    pub plain: bool,
    pub open: bool,
    pub exact: bool,
    pub member: bool,
    pub name_given: bool,
    pub role_agent_token: bool,
    pub agent_args_given: bool,
    pub task_arg_given: bool,
    pub split_options: bool,
    pub stdin: Stdin,
}

impl Args {
    pub fn resuming(&self) -> bool {
        !self.resume.is_empty() || !self.resume_id.is_empty()
    }
}

/// Bash `[[:space:]]` in a byte.
fn has_space(word: &OsStr) -> bool {
    word.as_bytes()
        .iter()
        .any(|b| matches!(b, b' ' | b'\t'..=b'\r'))
}

fn lossy(value: &OsStr) -> std::borrow::Cow<'_, str> {
    value.to_string_lossy()
}

/// Options and their checks, in bash order. `known` is `name_kind_for` for
/// an explicit agent without a role; `read_file` is `read_message_file`.
pub fn parse(
    argv: &[OsString],
    known: impl Fn(&OsStr) -> bool,
    read_file: impl FnOnce(&OsStr) -> Result<Vec<u8>, InputError>,
) -> Result<Args, Exit> {
    let mut a = Args {
        split_size: "50%".into(),
        ..Args::default()
    };
    let mut rest = argv;
    if let Some(first) = argv.first() {
        let agent = match first.as_bytes() {
            b"claude" | b"codex" => true,
            [] | [b'-', ..] => false,
            _ => !has_space(first),
        };
        if agent {
            a.agent = first.clone();
            rest = &argv[1..];
        }
    }
    let mut cmd = cli::ordered(cli::spawn());
    while let Some(word) = rest.first() {
        if word == "--" {
            a.agent_args_given = true;
            a.agent_args = rest[1..].to_vec();
            break;
        }
        if !word.as_bytes().starts_with(b"-") {
            match positional(&mut a, word, &rest[1..]) {
                Some(tail) => {
                    rest = tail;
                    continue;
                }
                None => break,
            }
        }
        match cli::step(&mut cmd, rest) {
            cli::Step::Invalid => return Err(Exit::Usage),
            cli::Step::Help => return Err(Exit::Help),
            cli::Step::Option(key, value) => {
                rest = &rest[1 + usize::from(value.is_some())..];
                apply(&mut a, &key, value)?;
            }
        }
    }
    check::check(&mut a, known, read_file)?;
    Ok(a)
}

fn valued<'s>(a: &'s mut Args, flag: &[u8]) -> Option<(&'static str, &'s mut OsString)> {
    Some(match flag {
        b"--name" => ("--name needs a name", &mut a.name),
        b"--role" => ("--role needs a role", &mut a.role),
        b"--mission" => ("--mission needs an ID", &mut a.mission),
        b"--message-file" => ("--message-file needs a path", &mut a.message_file),
        b"--from" => ("", &mut a.from),
        b"--resume" => ("--resume needs a name", &mut a.resume),
        b"--resume-id" => ("--resume-id needs an id", &mut a.resume_id),
        b"--parent" => ("", &mut a.parent),
        b"--for" => ("", &mut a.for_name),
        b"--split" => (
            "--split needs an agent name or pane id",
            &mut a.split_target,
        ),
        b"--size" => ("--size needs a percentage (1% to 99%)", &mut a.split_size),
        _ => return None,
    })
}

fn switch<'s>(a: &'s mut Args, flag: &[u8]) -> Option<&'s mut bool> {
    Some(match flag {
        b"--plain" => &mut a.plain,
        b"--open" => &mut a.open,
        b"--exact" => &mut a.exact,
        b"--member" => &mut a.member,
        b"--here" => &mut a.here,
        b"--list-closed" => &mut a.list_closed,
        _ => return None,
    })
}

fn apply(a: &mut Args, key: &str, value: Option<OsString>) -> Result<(), Exit> {
    let bytes = key.as_bytes();
    let duplicate_file = key == "--message-file" && !a.message_file.is_empty();
    a.name_given |= key == "--name";
    a.split_options |= key == "--size";
    if let Some((need, slot)) = valued(a, bytes) {
        return match value.filter(|v| need.is_empty() || !v.is_empty()) {
            Some(_) if duplicate_file => die("--message-file may be specified only once"),
            Some(v) => {
                *slot = v;
                Ok(())
            }
            None if need.is_empty() => Err(Exit::Status(1)),
            None => die(need),
        };
    }
    if let Some(slot) = switch(a, bytes) {
        *slot = true;
        return Ok(());
    }
    if !a.split_direction.is_empty() {
        return die("choose only one of --right and --below");
    }
    a.split_direction = key.into();
    a.split_options = true;
    Ok(())
}

/// After `--role`, one bare word names the agent; anything else is task text.
fn positional<'t>(a: &mut Args, word: &OsStr, tail: &'t [OsString]) -> Option<&'t [OsString]> {
    if !a.role.is_empty() && a.agent.is_empty() && !has_space(word) {
        a.role_agent_token = true;
        a.agent = word.into();
        return Some(tail);
    }
    a.task_arg_given = true;
    let mut task = word.as_bytes().to_vec();
    for word in tail {
        task.push(b' ');
        task.extend_from_slice(word.as_bytes());
    }
    a.task = OsString::from_vec(task);
    None
}

pub fn unknown_agent(agent: &OsStr) -> String {
    let agent = lossy(agent);
    format!("unknown agent '{agent}': not a configured profile or executable on PATH")
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/home/user";
    const PROJECT: &str = "/tmp/state/project";

    fn os(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    fn known(agent: &OsStr) -> bool {
        matches!(
            agent.to_str(),
            Some("claude" | "codex" | "extra" | "other" | "git" | "other-agent")
        )
    }

    fn full(agent: &OsStr, _homes: &OsStr) -> bool {
        matches!(agent.to_str(), Some("claude" | "codex" | "extra" | "other"))
    }

    fn no_file(_: &OsStr) -> Result<Vec<u8>, InputError> {
        panic!("no message file expected")
    }

    fn run(words: &[&str]) -> Result<Args, Exit> {
        parse(&os(words), known, no_file)
    }

    #[test]
    fn resume_words_in_task_text_do_not_resume() {
        let a = run(&["codex", "fix", "the", "--resume", "flag"]).unwrap();
        assert!(!a.resuming());
        assert_eq!(a.task, "fix the --resume flag");
        let a = run(&["codex", "drop", "--resume-id", "use"]).unwrap();
        assert!(!a.resuming());
        assert_eq!(a.task, "drop --resume-id use");
    }

    #[test]
    fn resume_as_an_option_value_does_not_resume() {
        let a = run(&["--name", "--resume", "task"]).unwrap();
        assert!(!a.resuming());
        assert_eq!(a.name, "--resume");
        let a = run(&["--mission", "--resume-id", "task"]).unwrap();
        assert!(!a.resuming());
        assert_eq!(a.mission, "--resume-id");
    }

    #[test]
    fn resume_options_resume() {
        assert!(run(&["--resume", "worker"]).unwrap().resuming());
        assert!(run(&["--resume-id", "a1b2"]).unwrap().resuming());
        let a = run(&["codex", "task", "--", "--resume", "x"]).unwrap();
        assert!(!a.resuming());
    }

    fn rejected(words: &[&str]) -> String {
        match run(words) {
            Err(Exit::Die(text)) => text,
            other => panic!("{words:?}: expected die, got {other:?}"),
        }
    }

    fn named(kind: &str, words: &[&str], format: Option<&str>, live: &[&str]) -> String {
        let a = run(words).unwrap();
        named_args(kind, &a, &lossy(&a.name.clone()), format, live)
    }

    fn named_args(kind: &str, a: &Args, name: &str, format: Option<&str>, live: &[&str]) -> String {
        let n = Naming {
            kind,
            cwd: PROJECT,
            home: HOME,
            format,
        };
        spawn_name(&n, a, name, live, |x| live.contains(&x)).unwrap()
    }

    fn row(agent: &str, args: &str, source: &str) -> RoleRow {
        RoleRow {
            agent: agent.into(),
            args: args.into(),
            source: source.into(),
            homes: "work=/role".into(),
        }
    }

    fn select(words: &[&str], row: &RoleRow) -> Result<Selection, String> {
        let a = run(words).unwrap();
        select_role(&a, row, OsStr::new("work=/caller"), full, |a, _| known(a))
    }

    fn env_of<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |key| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| v.into())
    }

    // spawn-names.sh

    #[test]
    fn spawn_names_prefixed_names_and_collisions() {
        assert_eq!(
            named("claude", &["claude", "--name", "review"], None, &[]),
            "claude-project-review"
        );
        assert_eq!(
            named("codex", &["codex", "--name", "build"], None, &[]),
            "codex-project-build"
        );
        assert_eq!(
            named("codex", &["extra", "--name", "profile"], None, &[]),
            "codex-project-profile"
        );
        assert_eq!(named("codex", &["extra"], None, &[]), "codex-project-1");
        let existing = named(
            "codex",
            &["codex", "--name", "codex-project-existing"],
            None,
            &[],
        );
        assert_eq!(existing, "codex-project-existing");
        let live = ["codex-project-build", "codex-project-build-2"];
        assert_eq!(
            named("codex", &["codex", "--name", "build"], None, &live[..1]),
            "codex-project-build-2"
        );
        assert_eq!(
            named("codex", &["codex", "--name", "build"], None, &live),
            "codex-project-build-3"
        );
        let sanitised = named("codex", &["codex", "--name", "Auth Review"], None, &[]);
        assert_eq!(sanitised, "codex-project-Auth-Review");
    }

    #[test]
    fn spawn_names_exact_refuses_spaces_rather_than_sanitising() {
        let a = run(&["codex", "--name", "Auth Review", "--exact"]).unwrap();
        let n = Naming {
            kind: "codex",
            cwd: PROJECT,
            home: HOME,
            format: None,
        };
        let error = spawn_name::<&str>(&n, &a, "Auth Review", &[], |_| false).unwrap_err();
        assert_eq!(
            error.to_string(),
            "invalid name 'Auth Review' (use letters, digits, . _ ~ and -)"
        );
        assert_eq!(
            named("codex", &["codex", "--name", "raw", "--exact"], None, &[]),
            "raw"
        );
        assert_eq!(
            named(
                "codex",
                &["codex", "--exact", "--name", "raw"],
                None,
                &["raw"]
            ),
            "raw-2"
        );
    }

    #[test]
    fn spawn_names_home_uses_tilde_and_automatic_names_keep_format() {
        let a = run(&["claude", "--name", "home"]).unwrap();
        let n = Naming {
            kind: "claude",
            cwd: HOME,
            home: HOME,
            format: None,
        };
        assert_eq!(
            spawn_name::<&str>(&n, &a, "home", &[], |_| false).unwrap(),
            "claude-~-home"
        );
        let taken = ["codex-project-1"];
        assert_eq!(
            named("codex", &["codex"], Some("exact"), &taken),
            "codex-project-2"
        );
    }

    #[test]
    fn spawn_names_rejections() {
        assert_eq!(rejected(&["codex", "--exact"]), "--exact requires --name");
        assert_eq!(rejected(&["codex", "--name", ""]), "--name needs a name");
        let kept =
            "--resume keeps its recorded name; --name and --exact are only for new sub agents";
        assert_eq!(
            rejected(&["--resume", "claude-project-review", "--exact"]),
            kept
        );
        assert_eq!(
            rejected(&["--resume", "claude-project-review", "--name", "replacement"]),
            kept
        );
    }

    // spawn-name-settings.sh

    #[test]
    fn spawn_name_settings_format_option_env_and_flag() {
        assert_eq!(
            named(
                "claude",
                &["claude", "--name", "option-exact"],
                Some("exact"),
                &[]
            ),
            "option-exact"
        );
        let prefixed = named(
            "codex",
            &["codex", "--name", "env-prefixed"],
            Some("prefixed"),
            &[],
        );
        assert_eq!(prefixed, "codex-project-env-prefixed");
        assert_eq!(
            named(
                "claude",
                &["claude", "--exact", "--name", "flag-wins"],
                Some("prefixed"),
                &[]
            ),
            "flag-wins"
        );
        assert_eq!(
            named("codex", &["codex", "--name", "default"], None, &[]),
            "codex-project-default"
        );
    }

    #[test]
    fn spawn_name_settings_mission_precedes_role_name() {
        let worker = |live: &[&str]| {
            let a = run(&["--role", "worker", "--mission", "M7"]).unwrap();
            named_args("codex", &a, "worker", Some("exact"), live)
        };
        assert_eq!(worker(&[]), "codex-project-m7-worker");
        assert_eq!(
            worker(&["codex-project-m7-worker"]),
            "codex-project-m7-worker-2"
        );
        let plain = run(&["codex", "--mission", "M7"]).unwrap();
        assert_eq!(
            named_args("codex", &plain, "", None, &[]),
            "codex-project-m7"
        );
        let continuation = run(&["--role", "worker", "--mission", "M85-1"]).unwrap();
        assert_eq!(
            named_args("codex", &continuation, "worker", None, &[]),
            "codex-project-m85-1-worker"
        );
        let custom = [
            "--role",
            "worker",
            "--mission",
            "M7",
            "--name",
            "mission-custom",
        ];
        assert_eq!(
            named("codex", &custom, None, &[]),
            "codex-project-mission-custom"
        );
        let exact = [
            "--role",
            "worker",
            "--mission",
            "M7",
            "--name",
            "mission-exact",
            "--exact",
        ];
        assert_eq!(named("codex", &exact, None, &[]), "mission-exact");
    }

    #[test]
    fn spawn_name_settings_depth_limit() {
        let limit = "spawn depth limit (2) reached; do this task yourself";
        assert_eq!(check_depth("2", "2"), Err(limit.to_string()));
        assert!(check_depth("1", "1").is_err());
        assert_eq!(check_depth("1", "2"), Ok(()));
        assert_eq!(check_depth("2", "3"), Ok(()));
    }

    // spawn-role.sh

    #[test]
    fn spawn_role_default_resolution_printed_separately() {
        let s = select(
            &["--role", "runner"],
            &row("claude", "--model haiku", "default"),
        )
        .unwrap();
        assert_eq!(
            (s.agent.to_str(), s.name.to_str()),
            (Some("claude"), Some("runner"))
        );
        assert_eq!(s.agent_args, os(&["--model", "haiku"]));
        assert_eq!(s.homes, "work=/role");
        let line = resolution_line(OsStr::new("runner"), &s.agent, &s.agent_args, &s.source);
        assert_eq!(
            line,
            b"role=runner agent=claude args=\"--model haiku\" source=default"
        );
        assert_eq!(s.warning, None);
    }

    #[test]
    fn spawn_role_positional_override_explains_dropped_args() {
        let words = ["codex", "--role", "runner", "--name", "different"];
        let s = select(&words, &row("claude", "--model haiku", "default")).unwrap();
        let warning = "tmux-spawn: warning: codex overrides role runner; role args dropped (pass -- ARGS to supply them)";
        assert_eq!(s.warning.as_deref(), Some(warning));
        assert_eq!((s.source.as_str(), s.agent_args.len()), ("positional", 0));
        assert_eq!(s.homes, "work=/caller");
        let same = select(
            &["claude", "--role", "runner"],
            &row("claude", "--model haiku", "default"),
        )
        .unwrap();
        assert_eq!(same.agent_args, os(&["--model", "haiku"]));
    }

    #[test]
    fn spawn_role_explicit_args_and_bare_separator() {
        let runner = row("claude", "--model haiku", "default");
        let replaced = select(
            &[
                "--role", "runner", "--name", "replaced", "--", "--model", "x",
            ],
            &runner,
        )
        .unwrap();
        assert_eq!(
            (replaced.agent_args, replaced.name.to_str()),
            (os(&["--model", "x"]), Some("replaced"))
        );
        assert!(select(&["--role", "runner", "--"], &runner)
            .unwrap()
            .agent_args
            .is_empty());
        let after = select(
            &["codex", "--role", "runner", "--", "--model", "supplied"],
            &runner,
        )
        .unwrap();
        assert_eq!(
            (after.warning, after.agent_args),
            (None, os(&["--model", "supplied"]))
        );
        let option = select(
            &["--role", "runner"],
            &row("claude", "--model option-model", "option"),
        )
        .unwrap();
        assert_eq!(
            (option.agent_args, option.source.as_str()),
            (os(&["--model", "option-model"]), "option")
        );
    }

    #[test]
    fn spawn_role_path_command_after_role_requires_quoted_task() {
        let worker = row("codex", "", "default");
        let text = "unknown role agent 'git'; use claude, codex or a configured profile, or quote the task text";
        assert_eq!(
            select(
                &["--role", "worker", "git", "rebase", "onto", "main"],
                &worker
            ),
            Err(text.into())
        );
        let quoted = run(&["--role", "worker", "git rebase onto main"]).unwrap();
        assert_eq!(
            (quoted.agent.len(), quoted.task.to_str()),
            (0, Some("git rebase onto main"))
        );
        assert_eq!(
            with_preamble(&quoted.role, &quoted.mission, &quoted.task),
            "git rebase onto main"
        );
        let profile = select(
            &["--role", "worker", "extra", "--name", "role-profile"],
            &worker,
        )
        .unwrap();
        assert_eq!(profile.agent, "extra");
    }

    #[test]
    fn spawn_role_plain_chain_warning() {
        let a = run(&["--name", "plain", "Plain task"]).unwrap();
        let warning = "tmux-spawn: no --role; inheriting claude. Use --role ROLE to follow chain-config (or --plain to silence)";
        let chain = env_of(&[("TMUX_AGENTS_CHAIN_RUNNER_ARGS", "--model x")]);
        assert_eq!(
            plain_warning(&a, OsStr::new("claude"), OsStr::new(""), chain).as_deref(),
            Some(warning)
        );
        assert!(
            plain_warning(&a, OsStr::new("claude"), OsStr::new("worker"), env_of(&[])).is_some()
        );
        assert!(plain_warning(&a, OsStr::new("claude"), OsStr::new(""), env_of(&[])).is_none());
        let quiet = run(&["--plain", "--name", "quiet"]).unwrap();
        assert!(plain_warning(
            &quiet,
            OsStr::new("claude"),
            OsStr::new("main"),
            env_of(&[])
        )
        .is_none());
        let line = resolution_line(OsStr::new(""), OsStr::new("claude"), &[], "inherited");
        assert_eq!(line, b"role=none agent=claude args=\"\" source=inherited");
    }

    #[test]
    fn spawn_role_snapshot_resolution() {
        let s = select(
            &["--role", "runner"],
            &row("claude", "--model snapshot", "env"),
        )
        .unwrap();
        assert_eq!(
            (s.source.as_str(), s.agent_args),
            ("chain", os(&["--model", "snapshot"]))
        );
        let empty = select(&["--role", "runner"], &row("claude", "", "env")).unwrap();
        assert!(empty.agent_args.is_empty());
    }

    #[test]
    fn spawn_role_rejections() {
        assert_eq!(
            rejected(&["--role", "main"]),
            "main is started by the user, not spawned"
        );
        assert_eq!(
            rejected(&["--role", "mystery"]),
            "unknown chain role 'mystery'"
        );
        assert_eq!(rejected(&["--role"]), "--role needs a role");
        for incompatible in [
            &["--resume", "missing"][..],
            &["--resume-id", "missing"],
            &["--list-closed"],
        ] {
            let words = [&["--role", "runner"][..], incompatible].concat();
            assert_eq!(rejected(&words), "--role is only for new agents");
        }
        let here = ["--role", "runner", "--here", "--resume", "x"];
        assert_eq!(rejected(&here), "--role is only for new agents");
    }

    #[test]
    fn spawn_role_interface_preamble() {
        let line = interface_preamble("");
        assert!(line.starts_with("[interface] Load agent-chain. Dispatch, don't implement: spawn helpers with tmux-spawn --role ROLE: a worker"));
        let alias = run(&["--role", "secondary", "--name", "x", "Dispatch alias plan"]).unwrap();
        assert_eq!(alias.role, "interface");
        let body = with_preamble(&alias.role, &alias.mission, &alias.task);
        assert_eq!(body, OsString::from(format!("{line}\nDispatch alias plan")));
        let empty = run(&["--role", "interface", "--name", "empty"]).unwrap();
        assert_eq!(with_preamble(&empty.role, &empty.mission, &empty.task), "");
        let mission = interface_preamble("M9");
        assert!(
            mission.starts_with("[M9 interface] Load agent-chain.")
                && mission.contains("--role ROLE --mission M9: a worker")
        );
        assert!(mission.ends_with("End your turn immediately after dispatch."));
    }

    #[test]
    fn spawn_role_help_shows_mission_naming() {
        assert_eq!(run(&["--help"]), Err(Exit::Help));
        assert_eq!(run(&["codex", "-h"]), Err(Exit::Help));
        assert!(USAGE.contains("kind-project-m85-1-role"));
        assert!(USAGE.contains("tag the agent for the mission; keep its existing owner"));
        assert!(USAGE.starts_with("usage: tmux-spawn [AGENT] [options...] [task...]\n"));
        assert!(USAGE.ends_with("first on the agent's PATH.\n"));
        assert_eq!(run(&["--bogus"]), Err(Exit::Usage));
    }

    // spawn-profile.sh

    #[test]
    fn spawn_profile_inherited_explicit_and_saved_kinds() {
        let none = || None;
        let profile = |h: &OsStr| (h == "/tmp/other").then(|| OsString::from("other"));
        let shared = env_of(&[("TMUX_AGENTS_KIND", "codex"), ("CODEX_HOME", "/tmp/other")]);
        let recorded = inherited_agent("extra".into(), &shared, profile, none, known);
        assert_eq!(recorded, Ok("extra".into()));
        assert_eq!(
            inherited_agent("".into(), &shared, profile, none, known),
            Ok("other".into())
        );
        let plain = env_of(&[("TMUX_AGENTS_KIND", "codex")]);
        assert_eq!(
            inherited_agent("".into(), plain, profile, none, known),
            Ok("codex".into())
        );
        let explicit = run(&["other", "--exact", "--name", "explicit"]).unwrap();
        assert_eq!(explicit.agent, "other");
        let pane = || Some(OsString::from("node /bin/claude"));
        assert_eq!(
            inherited_agent("".into(), env_of(&[]), profile, pane, known),
            Ok("claude".into())
        );
        let unknown =
            "can't tell which agent you are; pass an agent command or configured Codex profile";
        assert_eq!(
            inherited_agent("".into(), env_of(&[]), profile, none, known),
            Err(unknown.into())
        );
        let stale = inherited_agent("gone".into(), env_of(&[]), profile, none, known).unwrap_err();
        assert_eq!(
            stale,
            "unknown inherited agent 'gone': configure its profile or pass an explicit agent"
        );
        assert_eq!(
            rejected(&["nosuch", "--name", "x"]),
            unknown_agent(OsStr::new("nosuch"))
        );
    }

    #[test]
    fn spawn_profile_legacy_snapshot_accounts() {
        let mut fields = os(&["v1", "work=/legacy"]);
        for i in 0..14 {
            fields.push(if i == 10 {
                "claude".into()
            } else {
                OsString::new()
            });
        }
        let snapshot = Legacy::decode(encode_agent_args(&fields).as_bytes()).unwrap();
        assert_eq!(snapshot.roles[5].0, "claude");
        assert!(snapshot
            .env()
            .contains(&("TMUX_AGENTS_CHAIN_RUNNER".into(), "claude".into())));
        let live = env_of(&[("TMUX_AGENTS_CHAIN_RUNNER", "claude")]);
        let homes = legacy_role_homes("runner", None, Some(&snapshot), &live);
        assert_eq!(homes, Some("work=/legacy".into()));
        assert_eq!(
            legacy_role_homes("worker", None, Some(&snapshot), &live),
            None
        );
        let owner = legacy_role_homes("runner", Some(OsStr::new("")), None, env_of(&[]));
        assert_eq!(owner, Some("".into()));
        let bad = Legacy::decode(encode_agent_args(&os(&["v2"])).as_bytes());
        assert_eq!(bad, Err("invalid legacy chain launch snapshot".into()));
    }

    #[test]
    fn spawn_profile_legacy_snapshot_becomes_a_named_profile() {
        let mut fields = os(&["v1", "work=/legacy"]);
        for i in 0..14 {
            fields.push(match i % 2 {
                0 => format!("agent{i}").into(),
                _ => "--x".into(),
            });
        }
        let snapshot = Legacy::decode(encode_agent_args(&fields).as_bytes()).unwrap();
        let rows = snapshot.profile_rows();
        assert!(rows.starts_with(b"main\tagent0\t--x\ndesigner\tagent2\t--x\ninterface\tagent4"));
        let json = ta_store::convert::profile(&rows).unwrap().value;
        let back = ta_core::config::profiles::old_rows(json);
        assert_eq!(ta_core::config::profiles::rows(&back).unwrap(), rows);
        assert_eq!(
            Legacy::profile_name("a0123456789ab"),
            "legacy-a0123456789ab"
        );
        fields[2] = OsString::new();
        let empty = Legacy::decode(encode_agent_args(&fields).as_bytes()).unwrap();
        let err = ta_store::convert::profile(&empty.profile_rows()).unwrap_err();
        assert!(err.contains("empty agent for main"), "{err}");
    }

    // spawn-agent-args.sh

    #[test]
    fn spawn_agent_args_custom_args_survive_encoding_and_quoting() {
        let awkward = os(&[
            "--model",
            "claude-fable-5-1",
            "two words",
            "quote'\" $HOME; *",
            "",
            "line\nbreak",
            "-dash",
        ]);
        let a = run(&[
            "claude",
            "--name",
            "forwarded",
            "--",
            "--model",
            "claude-fable-5-1",
            "two words",
            "quote'\" $HOME; *",
            "",
            "line\nbreak",
            "-dash",
        ])
        .unwrap();
        assert_eq!((a.agent_args.clone(), a.task.len()), (awkward.clone(), 0));
        let encoded = encode_agent_args(&awkward);
        assert_eq!(decode_agent_args(encoded.as_bytes()), awkward);
        assert_eq!(encode_agent_args(&[]), "");
        assert!(decode_agent_args(b"").is_empty());
        assert_eq!(encode_agent_args(&os(&["a"])), "YQA=");
        assert_eq!(decode_agent_args(b"YQBi"), os(&["a"]));
        let words: Vec<&OsStr> = [OsStr::new("x"), OsStr::new("it's"), OsStr::new("")].to_vec();
        assert_eq!(quote_command(&words), " 'x' 'it'\\''s' ''");
    }

    #[test]
    fn spawn_agent_args_task_sources_and_old_separator() {
        let file = |_: &OsStr| Ok(b"file task\n".to_vec());
        let a = parse(
            &os(&["codex", "--message-file", "f", "--", "--model", "m"]),
            known,
            file,
        )
        .unwrap();
        assert_eq!(
            (a.task.to_str(), a.agent_args.clone(), a.stdin),
            (Some("file task\n"), os(&["--model", "m"]), Stdin::Ignore)
        );
        assert_eq!(
            run(&["codex", "--", "--model", "m"]).unwrap().stdin,
            Stdin::Read
        );
        let old = run(&[
            "claude",
            "--name",
            "old-separator",
            "--",
            "Review src/auth.ts",
        ])
        .unwrap();
        assert!(separator_warning(&old)
            .unwrap()
            .contains("arguments after -- go to the agent"));
        assert!(separator_warning(&run(&["claude", "--", "-x y"]).unwrap()).is_none());
        let list = "--list-closed does not start an agent and cannot take agent arguments";
        assert_eq!(rejected(&["--list-closed", "--", "--flag"]), list);
        let external = run(&[
            "other-agent",
            "--name",
            "external",
            "--",
            "--flag",
            "space here",
        ])
        .unwrap();
        assert_eq!(external.agent, "other-agent");
    }

    #[test]
    fn spawn_agent_args_split_member_and_for() {
        let member = run(&[
            "claude", "--member", "--split", "%1", "--below", "--size", "30%", "--", "--model", "m",
        ])
        .unwrap();
        assert!(member.member && member.split_options);
        assert_eq!(
            (
                member.split_target.to_str(),
                member.split_direction.to_str(),
                member.split_size.to_str()
            ),
            (Some("%1"), Some("--below"), Some("30%"))
        );
        let owned = run(&["claude", "--for", "owner", "--split", "%1", "brief"]).unwrap();
        assert_eq!(
            (owned.for_name.to_str(), owned.task.to_str()),
            (Some("owner"), Some("brief"))
        );
        assert_eq!(
            rejected(&["--right", "--below"]),
            "choose only one of --right and --below"
        );
        assert_eq!(
            rejected(&["--size", "50%"]),
            "--right, --below and --size require --split"
        );
        assert_eq!(
            rejected(&["--split", "%1", "--size", "100%"]),
            "--size must be a percentage from 1% to 99%"
        );
        assert_eq!(
            rejected(&["--split", "%1", "--size", "0%"]),
            "--size must be a percentage from 1% to 99%"
        );
        assert_eq!(run(&["--from"]), Err(Exit::Status(1)));
    }

    // spawn-message-file.sh

    #[test]
    fn spawn_message_file_conflicts_and_modes() {
        let conflict = "--message-file conflicts with positional task text";
        assert_eq!(
            rejected(&[
                "codex",
                "--message-file",
                "f",
                "--name",
                "positional",
                "task"
            ]),
            conflict
        );
        assert_eq!(
            rejected(&["codex", "--message-file", "f", "--name", "empty-arg", ""]),
            conflict
        );
        assert_eq!(
            rejected(&["codex", "--message-file", "f", "--message-file", "f"]),
            "--message-file may be specified only once"
        );
        assert_eq!(
            rejected(&["codex", "--message-file", "f", "--resume", "main"]),
            "--message-file is only for a new sub agent"
        );
        assert_eq!(
            rejected(&["codex", "--message-file", "f", "--list-closed"]),
            "--message-file is only for a new sub agent"
        );
        assert_eq!(
            rejected(&["codex", "--message-file", ""]),
            "--message-file needs a path"
        );
        let missing = |_: &OsStr| {
            Err(InputError {
                text: "--message-file must name an existing regular file".into(),
                prefixed: true,
                status: 1,
            })
        };
        let refused = parse(&os(&["codex", "--message-file", "gone"]), known, missing);
        assert!(matches!(refused, Err(Exit::Input(e)) if e.status == 1));
        let empty = parse(&os(&["codex", "--message-file", "e"]), known, |_| {
            Ok(Vec::new())
        })
        .unwrap();
        assert_eq!(empty.task.len(), 0);
    }

    #[test]
    fn spawn_message_file_brief_sources() {
        let both = run(&["codex", "--from", "main", "--name", "both", "one line"]).unwrap();
        assert_eq!(both.stdin, Stdin::RejectData);
        assert_eq!(
            run(&["codex", "--name", "empty-positional", ""])
                .unwrap()
                .stdin,
            Stdin::RejectData
        );
        assert_eq!(
            run(&["codex", "--name", "stdin-only"]).unwrap().stdin,
            Stdin::Read
        );
        assert_eq!(run(&["--resume", "x"]).unwrap().stdin, Stdin::Ignore);
        assert_eq!(run(&["--list-closed"]).unwrap().stdin, Stdin::Ignore);
        let joined = run(&["codex", "several", "words", "here"]).unwrap();
        assert_eq!(
            (joined.task.to_str(), joined.task_arg_given),
            (Some("several words here"), true)
        );
        let unquoted = run(&["review this", "now"]).unwrap();
        assert_eq!(
            (unquoted.agent.len(), unquoted.task.to_str()),
            (0, Some("review this now"))
        );
    }

    #[test]
    fn spawn_here_and_resume_rules() {
        assert_eq!(
            rejected(&["--here"]),
            "--here requires --resume or --resume-id"
        );
        assert_eq!(
            rejected(&["--resume", "a", "--resume-id", "b"]),
            "choose --resume or --resume-id"
        );
        assert_eq!(
            rejected(&["--resume", "a", "--here", "--from", "me"]),
            "--here cannot be combined with --from or --parent"
        );
        let here_task =
            "--here only resumes a conversation; it cannot take a task, --for or --message-file";
        assert_eq!(
            rejected(&["--resume", "a", "--here", "--for", "x"]),
            here_task
        );
        assert_eq!(
            rejected(&["--resume", "a", "--member"]),
            "--resume restores membership from its record; --member is only for new agents"
        );
        assert_eq!(
            rejected(&["--resume", "a", "--split", "%1"]),
            "--resume reopens hidden; --split is only for new sub agents"
        );
        assert_eq!(
            rejected(&["--resume-id", "a", "--mission", "M1"]),
            "--mission and --open are only for new agents"
        );
        assert_eq!(check_sub_exit(OsStr::new("keep")), Ok(()));
        assert_eq!(
            check_sub_exit(OsStr::new("x")),
            Err("sub_exit must be shell or keep (got 'x')".into())
        );
    }
}
