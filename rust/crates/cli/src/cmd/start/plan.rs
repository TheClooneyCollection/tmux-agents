//! Start planning. The launcher supplies the frozen profile, picker and live pane probes.
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use ta_core::{roles, roles::Resolved, state::valid_agent_id};

pub const USAGE: &str = "usage: tmux-agents start AGENT [--name NAME [--exact]] [--role ROLE] [-- ARGS...]
       tmux-agents start ROLE [--name NAME] [-- ARGS...]
       tmux-agents start chain [DIR] [--new-window] [--target session[:index]] [--name NAME] [--profile NAME] [--pick|--no-pick] [--main AGENT] [--main-resume ID] [--interface AGENT (alias --secondary)] [--worker AGENT] [--designer AGENT] [--reviewer AGENT] [--runner AGENT] [--researcher AGENT]
";
const KEYS: &str = "agent agent_id tracked launch_hooks parent orphan_of member role mission peers peer_names closed state state_since worked last_turn turns turn_start turn_work turn_active started perm_since codex_startup_wait msg_waiting_since work_closed work_restored activity attention_since explicit_needs_you asking codex_thread notes_idle_since notes_digest_at notes_digest_sent_at turn_began last_delivered last_requester shell shell_command_id";
pub fn usage_status(args: &[OsString]) -> Option<i32> {
    let help = |v: &OsString| v == "-h" || v == "--help";
    match args.first() {
        None => Some(1),
        Some(k) if k.is_empty() => Some(1),
        Some(k) if help(k) || k == "chain" && args.get(1).is_some_and(help) => Some(0),
        _ => None,
    }
}

#[derive(Default, Debug)]
pub struct Chain {
    pub dir: Option<OsString>,
    pub window: OsString,
    pub target: OsString,
    pub new_window: bool,
    pub resume: Option<OsString>,
    pub profile: OsString,
    pub overrides: roles::Overrides,
    force: bool,
    skip: bool,
}

type Args<'a> = std::iter::Peekable<std::slice::Iter<'a, OsString>>;
fn value(it: &mut Args, flag: &str, what: &str) -> Result<OsString, String> {
    it.next()
        .filter(|s| !s.is_empty() && !s.as_bytes().starts_with(b"--"))
        .cloned()
        .ok_or_else(|| format!("{flag} needs {what}"))
}

impl Chain {
    pub fn parse(args: &[OsString]) -> Result<Self, String> {
        let mut c = Self::default();
        let mut flags = Vec::new();
        let mut it = args.iter().peekable();
        while let Some(arg) = it.next() {
            let flag = arg.to_string_lossy();
            match flag.as_ref() {
                "--new-window" => c.new_window = true,
                "--pick" => c.force = true,
                "--no-pick" => c.skip = true,
                "--profile" if !c.profile.is_empty() => return Err("duplicate --profile".into()),
                "--profile" => c.profile = value(&mut it, &flag, "a name")?,
                "--target" => {
                    c.target = value(&mut it, &flag, "a value")?;
                    if c.target.as_bytes().starts_with(b":") {
                        return Err("--target requires a session name before the colon".into());
                    }
                }
                "--name" => c.window = value(&mut it, &flag, "a value")?,
                "--main-resume" => {
                    c.resume = Some(
                        it.next_if(|v| !v.as_bytes().starts_with(b"--"))
                            .cloned()
                            .unwrap_or_default(),
                    )
                }
                f if f.starts_with("--") && roles::canon(&f[2..]).is_ok() => {
                    flags.extend([arg.clone(), value(&mut it, f, "an agent")?]);
                }
                f if f.starts_with('-') => return Err(format!("unknown chain argument '{f}'")),
                _ if c.dir.is_some() => return Err("only one directory is allowed".into()),
                _ => c.dir = Some(arg.clone()),
            }
        }
        if c.force && c.skip {
            return Err("--pick conflicts with --no-pick".into());
        }
        if c.force && (!flags.is_empty() || !c.profile.is_empty()) {
            return Err("--pick conflicts with --profile and role flags".into());
        }
        c.overrides = roles::parse_options(&flags)?;
        Ok(c)
    }

    pub fn pick<E>(
        &mut self,
        frozen: bool,
        picker: impl FnOnce(bool) -> Result<OsString, E>,
    ) -> Result<(), E> {
        let automatic = self.profile.is_empty() && self.overrides.is_empty();
        if automatic && !self.skip && !frozen && self.target.is_empty() {
            self.profile = picker(self.force)?;
        }
        Ok(())
    }

    pub fn placement(&self, in_tmux: bool) -> Placement {
        if !self.target.is_empty() {
            Placement::Target(self.target.clone())
        } else if !in_tmux {
            Placement::Outside
        } else if self.new_window || !self.window.is_empty() {
            Placement::Window
        } else {
            Placement::Current
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
pub enum Placement {
    Current,
    Window,
    Outside,
    Target(OsString),
}

#[derive(Default, Debug)]
pub struct Agent {
    pub kind: OsString,
    pub name: OsString,
    pub exact: bool,
    pub role: &'static str,
    pub args: Vec<OsString>,
    pub template_count: usize,
}

impl Agent {
    /// Resolve a role before parsing its options, as start does before checking --role.
    pub fn parse(
        kind: &OsStr,
        args: &[OsString],
        pwd: &OsStr,
        exact: bool,
        resolve: impl FnOnce(&str) -> Result<Resolved, String>,
    ) -> Result<Self, String> {
        let role = roles::canon(&kind.to_string_lossy()).unwrap_or_default();
        let mut a = Self {
            kind: kind.into(),
            exact,
            role,
            ..Self::default()
        };
        let defaults = if role.is_empty() {
            OsString::new()
        } else {
            let resolved = resolve(role)?;
            a.kind = resolved.agent;
            a.exact = true;
            resolved.args
        };
        let (given, explicit) = a.options(args)?;
        if !role.is_empty() {
            if role != a.role {
                return Err("--role conflicts with the selected role".into());
            }
            a.apply_role(pwd, &defaults, given);
        }
        if explicit && a.name.is_empty() {
            return Err("--exact requires --name".into());
        }
        Ok(a)
    }

    fn options(&mut self, args: &[OsString]) -> Result<(bool, bool), String> {
        let mut it = args.iter().peekable();
        let mut explicit = false;

        while let Some(arg) = it.next() {
            match arg.to_string_lossy().as_ref() {
                "--name" => {
                    self.name = it
                        .next()
                        .filter(|n| !n.is_empty())
                        .ok_or("--name needs a name")?
                        .clone()
                }
                "--role" => {
                    self.role =
                        roles::canon(&value(&mut it, "--role", "a role")?.to_string_lossy())?
                }
                "--exact" => {
                    self.exact = true;
                    explicit = true;
                }
                "--" => {
                    self.args = it.cloned().collect();
                    return Ok((true, explicit));
                }
                f => {
                    return Err(format!(
                        "unknown launcher argument '{f}' (agent arguments follow --)"
                    ))
                }
            }
        }
        Ok((false, explicit))
    }
    fn apply_role(&mut self, pwd: &OsStr, defaults: &OsStr, given: bool) {
        if self.name.is_empty() {
            let project = pwd.as_bytes().rsplit(|b| *b == b'/').next().unwrap();
            self.name =
                OsStr::from_bytes(if project.is_empty() { b"root" } else { project }).into();
            self.name.push(format!("-{}", self.role));
        }
        if !given || self.kind == "claude" && self.args.len() == 2 && self.args[0] == "--resume" {
            let first = defaults.as_bytes().split(|b| *b == b'\n').next().unwrap();
            let mut args: Vec<_> = first
                .split(|b| matches!(b, b' ' | b'\t'))
                .filter(|w| !w.is_empty())
                .map(|w| OsStr::from_bytes(w).to_owned())
                .collect();
            self.template_count = args.len();
            args.append(&mut self.args);
            self.args = args;
        }
    }

    pub fn check_kind(&self, known: impl FnOnce(&OsStr) -> bool) -> Result<(), String> {
        known(&self.kind).then_some(()).ok_or_else(|| {
            format!(
                "unknown agent '{}': not a configured profile or executable on PATH",
                self.kind.to_string_lossy()
            )
        })
    }
}

pub type Snapshot = BTreeMap<&'static str, Resolved>;
pub fn chain_prompt(snapshot: &Snapshot, profile: &OsStr) -> Result<OsString, String> {
    let mut prompt = OsString::from("start the chain. You are the main agent. Load the agent-chain skill.\nRole snapshot (role, agent, args, source):\n");
    prompt.push(OsString::from_vec(roles::print(snapshot, "", true, true)?));
    prompt.push("Explicit choices are for this chain and override instruction-file preferences.\nFor env/option/default choices, apply applicable CLAUDE.md/AGENTS.md member preferences before spawning. The current agent remains main.");
    if !profile.is_empty() {
        prompt.push("\nNamed profile ");
        prompt.push(profile);
        prompt.push(" is an explicit choice for every role.");
    }
    Ok(prompt)
}

pub fn role_env(snapshot: &Snapshot) -> Vec<OsString> {
    let mut env = vec![];
    for role in roles::ROLES {
        let key = roles::role_env(role);
        let entry = &snapshot[role];
        for (suffix, v) in [("", &entry.agent), ("_ARGS", &entry.args)] {
            let mut assignment = OsString::from(format!("{key}{suffix}="));
            assignment.push(v);
            env.push(assignment);
        }
    }
    env
}

pub fn verify_chain_terminal(
    own_tty: bool,
    stdout_tty: bool,
    foreground: impl FnOnce() -> bool,
    occupied: impl FnOnce(&str) -> bool,
) -> Result<(), String> {
    if !own_tty || !stdout_tty {
        return Err("start chain requires the pane own terminal; run from its shell or use --new-window (or --target for automation)".into());
    }
    if !foreground() {
        return Err("start chain must run in the terminal foreground; use --new-window for background launches".into());
    }
    let format: String = KEYS
        .split_whitespace()
        .map(|k| format!("#{{@{k}}}"))
        .collect();
    if occupied(&format) {
        return Err(
            "start chain requires a clean shell pane; quit the agent or use --new-window".into(),
        );
    }
    Ok(())
}

pub fn foreground() -> bool {
    // SAFETY: these POSIX calls take no pointers and query the calling process.
    unsafe {
        let group = libc::tcgetpgrp(0);
        group >= 0 && group == libc::getpgrp()
    }
}

pub fn owns_terminal(stdin_tty: &[u8], pane_tty: &[u8]) -> bool {
    !pane_tty.is_empty() && stdin_tty == pane_tty
}

const ALREADY_NAMED: &str = "is already named and start is not running from its own terminal; quit the agent and run start from this pane's shell, or use a fresh pane";

pub fn check_named(name: &str, own_tty: bool) -> Result<(), String> {
    if !name.is_empty() && !own_tty {
        return Err(format!("pane '{name}' {ALREADY_NAMED}"));
    }
    Ok(())
}

/// Only detection status 1 positively excludes a live wrapper. The launch
/// path still needs the atomic tmux guard when rotating the pin.
pub fn check_wrapper(
    pane: &str,
    id: &[u8],
    pin: &[u8],
    own_tty: bool,
    nested: bool,
    detect: impl FnOnce() -> i32,
) -> Result<(), String> {
    if !id.is_empty() && (!valid_agent_id(id) || pin != id || !own_tty || nested || detect() != 1) {
        return Err(format!(
            "cannot claim agent identity for pane {pane}; run start from a fresh pane"
        ));
    }
    Ok(())
}

const ROTATION_GUARD: &str = "#{==:#{@agent_id}:#{@codex_wrapper_id}:#{@agent}#{@tracked}#{@shell}#{@launch_hooks}#{@parent}#{@role}#{@state},";

/// Pass this condition to tmux if-shell -F immediately before rotating the ID.
pub fn rotation_guard(pane: &str, id: &str, owners: &str, record: bool) -> Option<String> {
    (owners == pane && !record && valid_agent_id(id.as_bytes()))
        .then(|| format!("{ROTATION_GUARD}{id}:{id}:}}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn argv(s: &str) -> Vec<OsString> {
        s.split_whitespace().map(Into::into).collect()
    }
    fn agent(s: &str) -> Result<Agent, String> {
        let args = argv(s);
        Agent::parse(
            &args[0],
            &args[1..],
            OsStr::new("/tmp/project"),
            false,
            |_| {
                Ok(Resolved {
                    agent: "claude".into(),
                    args: "--model sonnet".into(),
                    source: roles::Source::Env,
                })
            },
        )
    }
    #[test]
    fn start_pick_cancel_aborts() {
        let mut c = Chain::parse(&argv("tmp --new-window --pick")).unwrap();
        assert_eq!(
            c.pick(false, |force| {
                assert!(force);
                Err(1)
            }),
            Err(1)
        );
    }
    #[test]
    fn start_pick_picked_profile_reaches_selection() {
        let mut c = Chain::parse(&argv("missing --new-window")).unwrap();
        c.pick(false, |force| {
            assert!(!force);
            Ok::<_, ()>("bogus".into())
        })
        .unwrap();
        assert_eq!(c.profile, "bogus");
    }
    #[test]
    fn start_pick_usage_error() {
        for flags in ["--no-pick", "--profile beta", "--worker codex"] {
            assert!(Chain::parse(&argv(&format!("--pick {flags}")))
                .unwrap_err()
                .contains("conflicts"));
        }
    }
    #[test]
    fn start_pick_no_picker_with_flags() {
        for flags in [
            "--no-pick",
            "--profile nope",
            "--worker codex",
            "--target nosuch",
            "--pick --target s:2",
        ] {
            Chain::parse(&argv(flags))
                .unwrap()
                .pick::<()>(false, |_| panic!())
                .unwrap();
        }
        Chain::default().pick::<()>(true, |_| panic!()).unwrap();
    }
    #[test]
    fn start_takeover_exact_without_name() {
        assert_eq!(
            agent("codex --exact").unwrap_err(),
            "--exact requires --name"
        );
        assert!(agent("codex --name peer-label --exact").unwrap().exact);
    }
    #[test]
    fn start_takeover_wrong_terminal_and_fresh_pane() {
        for tty in [b"".as_slice(), b"/dev/other"] {
            assert!(check_named("peer", owns_terminal(tty, b"/dev/tty")).is_err());
        }
        assert!(check_named("peer", owns_terminal(b"tty", b"tty")).is_ok());
        assert!(check_named("", false).is_ok());
        assert!(check_wrapper("%1", b"", b"", false, false, || panic!()).is_ok());
    }
    #[test]
    fn start_takeover_unnamed_non_wrapper_and_mismatched_wrapper_id() {
        let id = b"a000000000088";
        for pin in [b"".as_slice(), b"a000000000089"] {
            assert!(check_wrapper("%1", id, pin, true, false, || panic!()).is_err());
        }
        for (tty, nested) in [(false, false), (true, true)] {
            assert!(check_wrapper("%1", id, id, tty, nested, || panic!()).is_err());
        }
    }
    #[test]
    fn start_takeover_running_wrapper_and_failed_process_lookup() {
        let id = b"a000000000088";
        for status in [0, 1, 2] {
            assert_eq!(
                check_wrapper("%1", id, id, true, false, || status).is_ok(),
                status == 1
            );
        }
    }
    #[test]
    fn launcher_agent_arguments_after_separator_remain_opaque() {
        let mut args = argv("--name foo -- --split --role nope");
        args.extend([OsString::new(), OsString::from_vec(vec![255])]);
        let a = Agent::parse(
            OsStr::new("codex"),
            &args,
            OsStr::new("/"),
            false,
            |_| panic!(),
        )
        .unwrap();
        assert_eq!(a.args, args[3..]);
        assert_eq!(a.name, "foo");
    }
    #[test]
    fn launcher_invalid_roles_rejected_before_new_window() {
        for role in roles::ROLES {
            let c = Chain::parse(&argv(&format!("--new-window --{role} missing"))).unwrap();
            let mut settings = ta_core::settings::Settings::new(Vec::new);
            assert!(roles::resolve(
                &roles::ROLES,
                &c.overrides,
                |_| None,
                &mut settings,
                |k| k != "missing"
            )
            .is_err());
        }
        assert!(agent("main --role worker").is_err());
        assert!(agent("missing").unwrap().check_kind(|_| false).is_err());
    }
    #[test]
    fn launcher_chain_carries_caller_environment() {
        let c = Chain::parse(&argv("--secondary extra --worker codex")).unwrap();
        let mut settings = ta_core::settings::Settings::new(Vec::new);
        let snapshot = roles::resolve(
            &roles::ROLES,
            &c.overrides,
            |_| None,
            &mut settings,
            |_| true,
        )
        .unwrap();
        let env = role_env(&snapshot);
        assert!(env.contains(&"TMUX_AGENTS_CHAIN_SECONDARY=extra".into()));
        assert!(env.contains(&"TMUX_AGENTS_CHAIN_WORKER=codex".into()));
        let prompt = chain_prompt(&snapshot, OsStr::new("alpha")).unwrap();
        assert!(prompt.to_string_lossy().contains("interface\textra"));
        assert!(prompt
            .to_string_lossy()
            .ends_with("Named profile alpha is an explicit choice for every role."));
    }
    #[test]
    fn launcher_role_resume_and_explicit_arguments() {
        let a = agent("secondary -- --resume id").unwrap();
        assert_eq!(a.name, "project-interface");
        assert_eq!(a.args, argv("--model sonnet --resume id"));
        assert_eq!(a.template_count, 2);
        assert!(agent("main --").unwrap().args.is_empty());
        assert_eq!(agent("main").unwrap().args, argv("--model sonnet"));
    }
    #[test]
    fn launcher_chain_current_pane_and_target() {
        assert_eq!(usage_status(&[]), Some(1));
        assert_eq!(usage_status(&argv("chain -h")), Some(0));
        assert_eq!(Chain::default().placement(true), Placement::Current);
        assert_eq!(Chain::default().placement(false), Placement::Outside);
        assert!(Chain::parse(&argv("--target :1")).is_err());
        let c = Chain::parse(&argv("--main-resume --name team")).unwrap();
        assert_eq!(c.resume, Some(OsString::new()));
        assert_eq!(c.placement(true), Placement::Window);
        assert_eq!(
            Chain::parse(&argv("--target s:2"))
                .unwrap()
                .placement(false),
            Placement::Target("s:2".into())
        );
    }
    #[test]
    fn launcher_chain_requires_clean_foreground_terminal() {
        for (own, out) in [(false, true), (true, false)] {
            assert!(verify_chain_terminal(own, out, || panic!(), |_| panic!()).is_err());
        }
        assert!(verify_chain_terminal(true, true, || false, |_| panic!()).is_err());
        assert!(
            verify_chain_terminal(true, true, || true, |fmt| fmt.contains("#{@agent_id}")).is_err()
        );
        assert!(verify_chain_terminal(true, true, || true, |_| false).is_ok());
    }

    #[test]
    fn start_takeover_tracked_wrapper_named_record_and_another_live_owner() {
        let id = "a000000000088";
        assert!(rotation_guard("%1", id, "%1", true).is_none());
        assert!(rotation_guard("%1", id, "%1\n%2", false).is_none());
        let guard = rotation_guard("%1", id, "%1", false).unwrap();
        assert_eq!(guard,"#{==:#{@agent_id}:#{@codex_wrapper_id}:#{@agent}#{@tracked}#{@shell}#{@launch_hooks}#{@parent}#{@role}#{@state},a000000000088:a000000000088:}");
    }
}
