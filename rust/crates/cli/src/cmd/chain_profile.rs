mod scope;
use crate::{fallback, units::Outcome};
use std::{
    env,
    ffi::{OsStr, OsString},
    io::{self, Read, Write},
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    process::{Command, ExitCode, Stdio},
};
use ta_core::{config::profiles, ids, kv, launch, settings::Settings};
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

fn validate(data: &[u8]) -> Result<(), String> {
    if data.iter().any(|c| matches!(c,0..=8|11..=31|127)) {
        return Err("control byte in definition".into());
    }
    let lines: Vec<_> = kv::lines_of(data).collect();
    if lines.len() != 7 {
        return Err("expected seven canonical rows".into());
    }
    let mut agents = Vec::new();
    for (role, line) in profiles::ROLES.into_iter().zip(lines) {
        let parts: Vec<_> = line.split(|b| *b == b'\t').collect();
        let role = std::str::from_utf8(role).unwrap();
        if parts.len() != 3
            || parts[0] != role.as_bytes()
            || parts[1].is_empty()
            || parts[1].contains(&b' ')
        {
            return Err(format!("invalid {role} row"));
        }
        agents.push((role, OsStr::from_bytes(parts[1])));
    }
    let tmux = Tmux::from_env().ok();
    if let Some(t) = &tmux {
        t.require_tmux().map_err(|e| {
            eprintln!("tmux-agents-chain-profile: {e}");
            String::new()
        })?
    }
    let mut settings = Settings::new(|| {
        tmux.as_ref()
            .map_or_else(Vec::new, |t| options::show_options(Some(t)))
    });
    let homes = options::codex_homes(tmux.as_ref(), &mut settings);
    for (role, agent) in agents {
        if !known(agent, &homes) {
            return Err(format!(
                "unknown {role} agent '{}'",
                agent.to_string_lossy()
            ));
        }
    }
    Ok(())
}

fn caller(from: &OsStr) -> Result<OsString, String> {
    let output = helper(
        "chain-profile",
        r#"
FROM_PANE=$1
[ -n "$FROM_PANE" ] || require_trusted_pane MAIN
require_tmux
case "$FROM_PANE" in ''|%*) ;; *) [ -n "$(find_pane "$FROM_PANE")" ] || die "no agent named '$FROM_PANE'" ;; esac
self_pane"#,
        &[from],
    )?;
    let pane = OsStr::from_bytes(output.strip_suffix(b"\n").unwrap_or(&output));
    if Tmux::from_env().ok().as_ref().and_then(trusted).is_some()
        && env::var_os("TMUX_PANE").as_deref() != Some(pane)
    {
        return Err("can only switch your own root main".into());
    }
    Ok(pane.to_owned())
}

fn check_main(pane: &OsStr) -> Result<(), String> {
    let live = helper(
        "chain-profile",
        r#"
pane=$1
pane_alive "$pane" || die 'requires a live named root main'
tmux display-message -p -t "$pane" '#{@agent}	#{pane_dead}	#{@shell}	#{@parent}	#{@role}'
"#,
        &[pane],
    )?;
    let live = live.strip_suffix(b"\n").unwrap_or(&live);
    let fields: Vec<_> = live.split(|b| *b == b'\t').collect();
    if fields.len() != 5 || fields[0].is_empty() {
        return Err("requires a live named root main".into());
    }
    if fields[1] == b"1" {
        return Err("requires a live root main".into());
    }
    if fields[2] == b"1" {
        return Err(format!(
            "{} is a shell, not an agent",
            String::from_utf8_lossy(fields[0])
        ));
    }
    if !fields[3].is_empty() {
        return Err("only a root main can switch profiles".into());
    }
    if fields[4] != b"main" {
        return Err("requires explicit role main".into());
    }
    Ok(())
}

fn root(pane: &OsStr, previous: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let changed = "chain identity changed during selection";
    let failure = if previous.is_some() {
        changed
    } else {
        "cannot verify chain root"
    };
    check_main(pane)?;
    let id = if let Ok(t) = Tmux::from_env() {
        let snapshot = super::chain_config::Snapshot::read(&t).map_err(|_| failure)?;
        snapshot.root(pane.as_bytes()).unwrap_or_default().to_vec()
    } else {
        helper(
            "chain-profile",
            r#"chain_profile_find_root "$1" && printf %s "$chain_profile_root""#,
            &[pane],
        )
        .map_err(|_| failure)?
    };
    let current = helper("chain-profile", r#"pane_agent_id "$1""#, &[pane]).unwrap_or_default();
    if id.is_empty()
        || current.strip_suffix(b"\n").unwrap_or(&current) != id
        || previous.is_some_and(|p| p != id)
    {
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
    let selection = helper(
        "chain-profile",
        r#"
chain_options_parse
chain_profile_select "$1" || exit 1
printf '%s\t%s\t%s' "$chain_profile_blob" "$chain_profile_name" "$chain_profile_revision"
"#,
        &[name],
    )?;
    let mut fields = selection.splitn(2, |b| *b == b'\t');
    let blob = fields.next().unwrap();
    if blob.is_empty() {
        return Err("profile selection is empty".into());
    }
    root(&pane, Some(&id))?;
    helper(
        "chain-profile",
        r#"chain_profile_publish "$1" "$2""#,
        &[OsStr::from_bytes(&id), OsStr::from_bytes(blob)],
    )
    .map_err(|_| "could not publish profile")?;
    io::stdout()
        .write_all(&[id.as_slice(), b"\t", fields.next().unwrap(), b"\n"].concat())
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
