mod main;
pub(super) mod scope;
use crate::units::Outcome;
use main::{caller, check_main};
pub(super) use scope::{base64, lookup, parse_records, publish, read_records, records_text, Scope};
use std::{
    env,
    ffi::{OsStr, OsString},
    io::{self, Read, Write},
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    process::{Command, ExitCode, Stdio},
};
use ta_core::{
    config::active::{self, Active},
    ids, launch,
    settings::Settings,
};
use ta_tmux::{cmd::Tmux, options};

pub(super) fn known(agent: &OsStr, homes: &OsStr) -> bool {
    launch::full_agent_kind(agent, homes)
        || launch::agent_executable(
            agent,
            env::var_os("TMUX_SPAWN_BIN").as_deref(),
            &env::var_os("PATH").unwrap_or_default(),
            |p| {
                p.metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            },
        )
        .is_some()
}

pub(super) fn trusted(t: &Tmux) -> Option<String> {
    let pane = env::var("TMUX_PANE").ok()?;
    let id = env::var("TMUX_AGENTS_ID").ok()?;
    if !ids::valid_agent_id(&id)
        || !pane
            .strip_prefix('%')
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let value = t
        .run(&["display-message", "-p", "-t", &pane, "#{@agent_id}"])
        .ok()?
        .stdout;
    (value.strip_suffix(b"\n").unwrap_or(&value) == id.as_bytes()).then_some(id)
}

/// Print `chain profile: MSG` and fail quietly.
fn profile_error(msg: Vec<u8>) -> String {
    let _ = io::stderr().write_all(&[b"chain profile: ", &msg[..], b"\n"].concat());
    String::new()
}

/// `[ -n "${TMUX:-}" ] && require_tmux`.
fn require(tmux: Option<&Tmux>) -> Result<(), String> {
    if let Some(t) = tmux {
        t.require_tmux().map_err(|e| {
            eprintln!("tmux-agents-chain-profile: {e}");
            String::new()
        })?
    }
    Ok(())
}

/// `resolve_codex_homes`, with no settings outside tmux.
fn codex_homes(tmux: Option<&Tmux>) -> OsString {
    let mut settings =
        Settings::new(|| tmux.map_or_else(Vec::new, |t| options::show_options(Some(t))));
    options::codex_homes(tmux, &mut settings)
}

/// The agent checks of `chain_profile_validate_rows`, after its tmux check.
fn check_agents(
    rows: &[(Vec<u8>, Vec<u8>); 7],
    tmux: Option<&Tmux>,
    homes: &OsStr,
) -> Result<(), String> {
    require(tmux)?;
    active::check_agents(rows, |a| known(OsStr::from_bytes(a), homes)).map_err(profile_error)
}

/// `chain_profile_validate_rows` with the Codex homes it resolves itself.
pub(super) fn validate(data: &[u8]) -> Result<(), String> {
    let rows = active::rows(data).map_err(profile_error)?;
    let tmux = Tmux::from_env().ok();
    let homes = codex_homes(tmux.as_ref());
    check_agents(&rows, tmux.as_ref(), &homes)
}

/// `chain_options_parse` with no overrides, then `chain_profile_select NAME`.
pub(super) fn select(name: &OsStr) -> Result<Option<Active>, String> {
    let tmux = Tmux::from_env().ok();
    require(tmux.as_ref())?;
    let argv = [b"select".to_vec(), name.as_bytes().to_vec()];
    let selection = super::config::catalog::catalog(&argv).map_err(|e| {
        let _ = io::stderr().write_all(&e.stderr);
        String::new()
    })?;
    let Some((name, rows)) = active::split_selection(&selection) else {
        return Ok(None);
    };
    let homes = codex_homes(tmux.as_ref());
    let rows = active::rows(&rows).map_err(profile_error)?;
    check_agents(&rows, tmux.as_ref(), &homes)?;
    let random = active::random().map_err(|e| {
        let _ = io::stderr().write_all(&[&e[..], b"\n"].concat());
        String::new()
    })?;
    let picked = Active::from_rows(&name, rows, homes.as_bytes());
    picked.freeze(random).map(Some).map_err(profile_error)
}

/// `pane_agent_id PANE`, one trailing newline dropped.
fn pane_agent_id(pane: &OsStr) -> Vec<u8> {
    let out = Command::new("tmux")
        .args([
            OsStr::new("display-message"),
            "-p".as_ref(),
            "-t".as_ref(),
            pane,
        ])
        .arg("#{@agent_id}")
        .stderr(Stdio::null())
        .output();
    let out = out.ok().filter(|o| o.status.success()).map(|o| o.stdout);
    let out = out.unwrap_or_default();
    out.strip_suffix(b"\n")
        .map_or_else(|| out.clone(), <[u8]>::to_vec)
}

fn root(pane: &OsStr, previous: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let changed = "chain identity changed during selection";
    let failure = if previous.is_some() {
        changed
    } else {
        "cannot verify chain root"
    };
    check_main(pane)?;
    let (panes, records) = scope::snapshot().map_err(|()| failure)?;
    let found = scope::Scope::new(&panes, &records).find_root(pane.as_bytes());
    let id = found.map(|r| r.id).unwrap_or_default();
    if id.is_empty() || pane_agent_id(pane) != id || previous.is_some_and(|p| p != id) {
        return Err(if previous.is_some() {
            changed
        } else {
            "caller is not the chain root"
        }
        .into());
    }
    Ok(id)
}

fn switch(name: &OsStr, from: &OsStr) -> Result<(), String> {
    let pane = caller(from)?;
    let id = root(&pane, None)?;
    let Some(picked) = select(name)? else {
        return Err("profile selection is empty".into());
    };
    root(&pane, Some(&id))?;
    scope::publish(&id, &picked.blob, b"").map_err(|()| "could not publish profile")?;
    io::stdout()
        .write_all(&[&id[..], b"\t", &picked.name, b"\t", &picked.revision, b"\n"].concat())
        .map_err(|e| e.to_string())
}

fn validate_rows() -> Result<ExitCode, String> {
    let mut data = vec![];
    io::stdin()
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    Ok(match validate(&data) {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            if !msg.is_empty() {
                eprintln!("chain profile: {msg}")
            }
            ExitCode::FAILURE
        }
    })
}

fn dispatch(args: &[OsString]) -> Result<ExitCode, String> {
    use super::chain_args::{self, profile_code};
    let mut cmd = chain_args::chain_profile().bin_name("tmux-agents chain-profile");
    let m = match chain_args::matches(cmd.clone(), args) {
        Ok(m) => m,
        Err(e) => return Ok(chain_args::report(&e, profile_code(args))),
    };
    if m.get_flag("validate-rows") {
        return validate_rows();
    }
    let value =
        |m: &clap::ArgMatches, key: &str| m.try_get_one::<OsString>(key).ok().flatten().cloned();
    let (command, tail): (&str, Vec<_>) = match m.subcommand() {
        None => {
            println!("{}", cmd.render_help());
            return Ok(ExitCode::SUCCESS);
        }
        Some(("use", sub)) => {
            let from = value(sub, "from").unwrap_or_default();
            return switch(&value(sub, "NAME").unwrap(), &from).map(|_| ExitCode::SUCCESS);
        }
        Some(("default", sub)) => match sub.subcommand() {
            Some(("set", set)) => ("default-set", value(set, "NAME").into_iter().collect()),
            Some(("clear", _)) => ("default-clear", vec![]),
            _ => ("default", vec![]),
        },
        Some((name, sub)) => (
            name,
            ["NAME", "FILE"]
                .iter()
                .filter_map(|k| value(sub, k))
                .collect(),
        ),
    };
    let mut argv = vec!["profile".into(), command.into()];
    argv.extend(tail);
    Ok(super::config::run(&argv).unwrap_or(ExitCode::FAILURE))
}

pub fn run(args: &[OsString]) -> Outcome {
    Some(dispatch(args).unwrap_or_else(|msg| {
        if !msg.is_empty() {
            eprintln!("tmux-agents-chain-profile: {msg}")
        }
        ExitCode::FAILURE
    }))
}
