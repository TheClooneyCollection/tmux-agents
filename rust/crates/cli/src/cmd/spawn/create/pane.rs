//! The new agent: its name, identity, task file and record, then its pane,
//! adopted and released only once every pane-state write is done.
//! `bin/tmux-spawn` lines 815 to 917.

use super::super::parse::{encode_agent_args, spawn_name, unknown_agent, Args, Naming};
use super::caller::{lift, panes, panes as panes_for, Caller};
use super::profile::Choice;
use super::shell::Shell;
use super::task::{gate, run_command, temp_file, uuid, write_task};
use super::{die, env_text, kind_for, lossy, status, Fail};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::PathBuf;
use ta_core::launch::full_agent_kind;
use ta_tmux::cmd::Tmux;
use ta_tmux::spawn::{self as tm, display, Launch};

/// Everything decided before a pane exists.
pub struct Plan {
    pub name: String,
    /// The new pane, once it exists.
    pub pane: String,
    pub session: String,
    pub cwd: String,
    pub depth: String,
    pub id: String,
    pub message: String,
    pub file: PathBuf,
    pub sid: String,
    pub args: String,
    /// The task was for a command without an initial-prompt contract.
    pub manual: bool,
    pub task: bool,
}

/// `name_for`, `format_given_name` and `unique_name` over one pane list.
fn new_name(tmux: &Tmux, a: &Args, kind: &str, cwd: &str, format: &str) -> Result<String, Fail> {
    let panes = tmux.run(&["list-panes", "-a", "-F", "#{@agent}"]);
    let panes = panes.map(|o| o.stdout).unwrap_or_default();
    let panes = String::from_utf8_lossy(&panes).into_owned();
    let taken: Vec<&str> = panes.lines().collect();
    let naming = Naming {
        kind,
        cwd,
        home: &env_text("HOME"),
        format: Some(format),
    };
    let given = lossy(&a.name).into_owned();
    let lookup = panes_for(tmux, &lossy(&a.from));
    let live = |n: &str| !lookup.find_pane(n).is_empty();
    spawn_name(&naming, a, &given, &taken, live).or_else(|e| die(e.to_string()))
}

/// Name, session, identity, task file and session id, in bash order.
pub fn plan(
    tmux: &Tmux,
    sh: &Shell,
    a: &mut Args,
    c: &Caller,
    ch: &Choice,
    format: &str,
) -> Result<Plan, Fail> {
    let depth = c.depth.trim().parse::<i64>().unwrap_or(0) + 1;
    let cwd = display(tmux, &c.pane, "#{pane_current_path}").ok_or(1u8)?;
    let Some(kind) = kind_for(&ch.agent, &ch.homes) else {
        return die(unknown_agent(&ch.agent));
    };
    let name = new_name(tmux, a, &kind, &cwd, format)?;
    let session = sh.call(r#"agents_session_for "$1""#, &[cwd.as_ref()])?;
    let manual = !full_agent_kind(&ch.agent, &ch.homes) && !a.task.is_empty();
    if manual {
        a.task.clear();
    }
    let id = sh.call("new_agent_id", &[])?;
    let message = match a.task.is_empty() {
        true => String::new(),
        false => ta_core::ids::new_message_id().map_err(|_| 1u8)?,
    };
    let p = Plan {
        name,
        pane: String::new(),
        session,
        cwd,
        depth: depth.to_string(),
        id,
        message,
        args: encode_agent_args(&a.agent_args),
        file: temp_file()?,
        sid: if ch.agent == "claude" {
            uuid()
        } else {
            String::new()
        },
        manual,
        task: !a.task.is_empty(),
    };
    if p.task {
        write_task(sh.bin(), a, c, &p.name, &p, &ch.agent)?;
    }
    Ok(p)
}

const RECORD: &str = r#"id="$1" owner="$2"; shift 2
while [ "$#" -gt 0 ]; do
  if [ "$1" = parent ]; then record_set "$id" parent "$(ensure_agent_id "$owner")"
  else record_set "$id" "$1" "$2"; fi
  shift 2
done"#;

/// The session record, so a closed agent can be reopened.
pub fn record(sh: &Shell, a: &Args, c: &Caller, ch: &Choice, p: &Plan) -> Result<(), Fail> {
    let mut rows: Vec<(&str, OsString)> = vec![
        ("name", p.name.clone().into()),
        ("kind", ch.agent.clone()),
        ("id", p.sid.clone().into()),
        ("dir", p.cwd.clone().into()),
        ("parent", OsString::new()),
        ("parent_name", c.owner_name.clone().into()),
        ("depth", p.depth.clone().into()),
    ];
    let mut opt = |key, value: &OsStr, on: bool| on.then(|| rows.push((key, value.into())));
    opt("member", "1".as_ref(), a.member);
    opt("mission", &a.mission, !a.mission.is_empty());
    opt("role", &a.role, !a.role.is_empty());
    opt("cli_args", p.args.as_ref(), true);
    opt("cli_args_known", "1".as_ref(), true);
    opt("chain_launch_codex_homes", &ch.homes, true);
    opt("chain_launch_codex_homes_known", "1".as_ref(), true);
    opt(
        "chain_legacy_inherited",
        ch.legacy_root.as_ref(),
        !ch.legacy_root.is_empty(),
    );
    opt("chain_root", ch.root.as_ref(), !ch.root.is_empty());
    if let Some((name, revision)) = &ch.profile {
        rows.push(("chain_launch_profile", name.clone()));
        rows.push(("chain_launch_revision", revision.clone()));
    }
    let mut args: Vec<&OsStr> = vec![p.id.as_ref(), c.owner.as_ref()];
    for (key, value) in &rows {
        args.extend([OsStr::new(key), value.as_os_str()]);
    }
    sh.call(RECORD, &args).map(|_| ())
}

/// Open the window or split; the pane id, or the failure after removing
/// the task file.
pub fn open(
    tmux: &Tmux,
    sh: &Shell,
    a: &Args,
    c: &Caller,
    ch: &Choice,
    p: &Plan,
    sub_exit: &str,
) -> Result<(String, String), Fail> {
    let gate = gate();
    let command = run_command(sh.bin(), &ch.agent, p, &gate);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let split = !c.split.is_empty();
    let launch = Launch {
        dir: p.cwd.as_ref(),
        command: &command,
        sub_exit: if split { sub_exit } else { "keep" },
        depth: &p.depth,
        codex_homes: &ch.homes,
        path: (!full_agent_kind(&ch.agent, &ch.homes)).then_some(path.as_os_str()),
    };
    let env = tm::launch_env(&launch, |k: &str| std::env::var_os(k));
    let pane = match split {
        true => tm::open_split(
            tmux,
            &c.split,
            a.split_direction == "--below",
            &a.split_size,
            &launch,
            env,
        ),
        false => tm::open_window(tmux, &p.session, &p.name, &launch, env),
    };
    match pane {
        Some(pane) => Ok((pane, gate)),
        None => {
            let _ = fs::remove_file(&p.file);
            Err(1)
        }
    }
}

/// Role and mission tags, work state and the `--for` activity line.
fn tag(tmux: &Tmux, sh: &Shell, a: &Args, c: &Caller, ch: &Choice, p: &Plan) -> Result<(), Fail> {
    let pane = p.pane.as_str();
    if !a.role.is_empty() {
        tm::set_pane(tmux, pane, "@role", &a.role)?;
    }
    if !a.mission.is_empty() {
        tm::set_pane(tmux, pane, "@mission", &a.mission)?;
    }
    match full_agent_kind(&ch.agent, &ch.homes) {
        true => {
            let state: &OsStr = if p.task {
                "working".as_ref()
            } else {
                "idle".as_ref()
            };
            sh.pass(r#"agent_start_work "$1" "$2""#, &[pane.as_ref(), state])?;
        }
        false => tm::set_pane(tmux, pane, "@tracked", "0".as_ref())?,
    }
    if !a.for_name.is_empty() {
        let activity = format!("waiting for its first task from {}", c.owner_name);
        tm::set_pane(tmux, pane, "@activity", activity.as_ref())?;
    }
    Ok(())
}

/// Identity, `adopt`, role and mission tags, work state, the mission log
/// and the registry, then the child's release.
pub fn adopt(
    tmux: &Tmux,
    sh: &Shell,
    a: &Args,
    c: &Caller,
    ch: &Choice,
    p: &Plan,
    shell_exit: bool,
) -> Result<(), Fail> {
    let pane = p.pane.as_str();
    sh.call(
        r#"ensure_agent_id "$1" "$2" >/dev/null"#,
        &[pane.as_ref(), p.id.as_ref()],
    )?;
    let split = !c.split.is_empty();
    tm::adopt_options(tmux, pane, split, shell_exit, a.member)?;
    let mut panes = panes(tmux, &lossy(&a.from));
    lift(panes.set_name(pane, &p.name))?;
    tm::set_pane(tmux, pane, "@parent", c.owner.as_ref())?;
    lift(panes.add_peer(&c.owner, pane))?;
    lift(panes.add_peer(pane, &c.owner))?;
    lift(panes.refresh_labels(true))?;
    status(std::process::Command::new(sh.bin().join("tmux-agents")).args(["--chip-layout", "on"]))?;
    tag(tmux, sh, a, c, ch, p)?;
    if !a.mission.is_empty() {
        let role = if a.role.is_empty() {
            "none".into()
        } else {
            lossy(&a.role)
        };
        let line = format!("spawned {} ({role})", p.name);
        let mut log = std::process::Command::new(sh.bin().join("tmux-agents"));
        log.args(["mission", "log", "--from", &p.name])
            .arg(&a.mission);
        status(log.args([line.as_str(), "--kind", "spawn"]))?;
    }
    sh.pass("registry sync", &[])
}
