mod main;
mod scope;
use crate::{fallback, units::Outcome};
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

const HELP: &str = "usage: tmux-agents chain-profile save NAME FILE|-
       tmux-agents chain-profile list|show NAME|delete NAME
       tmux-agents chain-profile default [set NAME|clear]
       tmux-agents chain-profile use NAME [--from MAIN]";
const USE: &str = "use requires NAME [--from MAIN]";

// Call the same shared library used by start, spawn and status. Its publisher
// owns the record lock and rechecks the live identity before rename.
pub(super) fn helper(unit: &str, body: &'static str, args: &[&OsStr]) -> Result<Vec<u8>, String> {
    let script = format!(
        r#"set -euo pipefail
here=$1
shift
. "$here/lib.sh"
. "$here/tmux-agents-chain-profile.sh"
{body}"#
    );
    let output = Command::new("bash")
        .arg("-c")
        .arg(script)
        .arg(format!("tmux-agents-{unit}"))
        .arg(fallback::bin_dir())
        .args(args)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(String::new())
    }
}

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
fn validate(data: &[u8]) -> Result<(), String> {
    let rows = active::rows(data).map_err(profile_error)?;
    let tmux = Tmux::from_env().ok();
    let homes = codex_homes(tmux.as_ref());
    check_agents(&rows, tmux.as_ref(), &homes)
}

/// `chain_options_parse` with no overrides, then `chain_profile_select NAME`.
fn select(name: &OsStr) -> Result<Option<Active>, String> {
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

fn switch(args: &[OsString]) -> Result<(), String> {
    let (name, from) = match args {
        [name] => (name, OsStr::new("")),
        [name, flag, from] if flag == "--from" && !from.is_empty() => (name, from.as_os_str()),
        _ => return Err(USE.into()),
    };
    if name.is_empty() {
        return Err(USE.into());
    }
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

fn dispatch(args: &[OsString]) -> Result<ExitCode, String> {
    let (cmd, args) = args
        .split_first()
        .map_or((OsStr::new(""), &[][..]), |(c, a)| (c.as_os_str(), a));
    let (command, tail) = match cmd.as_bytes() {
        b"" | b"-h" | b"--help" => {
            println!("{HELP}");
            return Ok(ExitCode::SUCCESS);
        }
        b"list" | b"show" | b"save" | b"delete" => (cmd.to_owned(), args),
        b"default" => match args {
            [] => (cmd.to_owned(), args),
            [a, ..] if a.is_empty() => return Err("unexpected empty argument".into()),
            [a, tail @ ..] if a == "set" || a == "clear" => {
                (format!("default-{}", a.to_string_lossy()).into(), tail)
            }
            _ => return Err("usage: chain-profile default [set NAME|clear]".into()),
        },
        b"use" => return switch(args).map(|_| ExitCode::SUCCESS),
        b"--validate-rows" => {
            if !args.is_empty() {
                return Err("validator takes rows only on stdin".into());
            }
            let mut data = vec![];
            io::stdin()
                .read_to_end(&mut data)
                .map_err(|e| e.to_string())?;
            return Ok(match validate(&data) {
                Ok(()) => ExitCode::SUCCESS,
                Err(msg) => {
                    if !msg.is_empty() {
                        eprintln!("chain profile: {msg}")
                    }
                    ExitCode::FAILURE
                }
            });
        }
        _ => {
            return Err(format!(
                "unknown chain-profile command '{}'",
                cmd.to_string_lossy()
            ))
        }
    };
    let mut argv = vec!["profile".into(), command];
    argv.extend_from_slice(tail);
    Ok(crate::trace::call("config", || super::config::run(&argv)).unwrap_or(ExitCode::FAILURE))
}

pub fn run(args: &[OsString]) -> Outcome {
    Some(dispatch(args).unwrap_or_else(|msg| {
        if !msg.is_empty() {
            eprintln!("tmux-agents-chain-profile: {msg}")
        }
        ExitCode::FAILURE
    }))
}
