//! Internal driver for shell suites, built only with the `test-units`
//! feature. Use the same stores and locks as commands.
use crate::{
    adapters::{self, native, sessions_dir, Real},
    turn_state::{event, Event},
    units::Outcome,
};
use std::{
    ffi::OsString,
    io::{self, Write},
    os::unix::ffi::OsStrExt,
    path::Path,
    process::ExitCode,
    time::{SystemTime, UNIX_EPOCH},
};
use ta_store::{identity, notes, paths::Paths};
use ta_tmux::{cmd::Tmux, prompt};

pub fn run(args: &[OsString]) -> Outcome {
    match args.first().and_then(|a| a.to_str()) {
        Some("work") => return super::work::run(&args[1..]),
        Some("ask-parse") => return super::ask_parse::unit::run(&args[1..]),
        _ => {}
    }
    let args = args
        .iter()
        .map(|s| s.to_str())
        .collect::<Option<Vec<_>>>()?;
    let (action, rest) = args.split_first()?;
    let tmux = Tmux::from_env_or_plain();
    if *action == "pane" {
        return adapters::Native("fixture").finish(pane(&tmux, rest));
    }
    let result = match *action {
        "profile" => profile(rest).map_err(|()| 1),
        _ => dispatch(&tmux, action, rest),
    };
    Some(match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => ExitCode::from(code),
    })
}

fn failed(e: io::Error) -> u8 {
    eprintln!("{e}");
    1
}

fn dispatch(t: &Tmux, action: &str, args: &[&str]) -> adapters::Status {
    match (action, args) {
        ("build", [agent, mode, sid, resume]) => {
            return build(agent, mode, sid, *resume == "resume")
        }
        ("chain-profile-seed", [id, blob, pane]) => {
            super::chain_profile::publish(id.as_bytes(), blob.as_bytes(), pane.as_bytes())
                .map_err(|()| 1)?
        }
        ("migrate", []) => super::migrate::turn_state(t).map_err(failed)?,
        ("project-hooks", [owner, read, write]) => {
            super::main_sequence::enable_for_test(owner.as_bytes(), read.as_ref(), write.as_ref())?
        }
        ("project-launcher", [dir, name, resume, named]) => {
            let r = [*dir, name, "", resume, "", named].map(|f| f.as_bytes().to_vec());
            let line = super::main_sequence::launcher_for_test(&r)?;
            io::stdout().write_all(&line).map_err(failed)?;
        }
        ("turn-begin", [pane, kind, source]) => event(pane, &Event::Start { kind, source })?,
        ("delivered", [pane, kind, token]) => event(pane, &Event::Delivered { kind, token })?,
        ("sweep", []) => sweep()?,
        ("core", _) => return crate::cmd::core::fixture(args),
        ("notes", _) => return note(args),
        ("command", [pane]) => println!("{}", native::agent_command(t, pane)),
        ("command", [pane, "--detect"]) => {
            use ta_tmux::options;
            let mut host = prompt::LiveProcesses {
                record_kind: |_: &str| String::new(),
                codex_homes: || options::codex_homes(Some(t), &mut options::settings(Some(t))),
            };
            let found = prompt::pane_agent_command(t, pane.as_ref(), true, &mut host)
                .map_err(|c| c as u8)?;
            println!("{found}");
        }
        ("prompt", [row, col, glyph, expected, screen]) => {
            if !prompt::prompt_input_matches(
                screen.as_bytes(),
                row,
                col,
                glyph.as_bytes(),
                expected.as_bytes(),
            ) {
                return Err(1);
            }
        }
        _ => return records(t, action, args),
    }
    Ok(())
}

fn records(t: &Tmux, action: &str, args: &[&str]) -> adapters::Status {
    let dir = sessions_dir();
    let host = &mut Real(t);
    match (action, args) {
        ("record-set", [id, key, value]) => {
            adapters::record_set(id, key.as_bytes(), value.as_bytes())?
        }
        ("record-get", [id, key]) => {
            let value = identity::record_get(&dir, id, key.as_bytes()).ok_or(1)?;
            io::stdout().write_all(&value).map_err(failed)?;
        }
        ("ids-by-name", [name]) => {
            for id in identity::record_ids_by_name(&dir, name.as_bytes()) {
                println!("{id}");
            }
        }
        ("new-id", []) => println!("{}", identity::new_agent_id(host, &dir).map_err(failed)?),
        ("ensure-id", [pane, id, mode]) => {
            let id = identity::ensure_agent_id(host, &dir, pane.as_bytes(), id, *mode == "wrapper")
                .map_err(failed)?
                .ok_or(1)?;
            println!("{id}");
        }
        ("ensure-ids", [root]) => {
            let root = (!root.is_empty()).then(|| Path::new(root));
            identity::ensure_agent_ids(host, &dir, root).map_err(failed)?;
        }
        ("record-closed", [pane]) => adapters::record_closed(t, pane)?,
        ("note-closed", [pane, closer]) => adapters::note_closed(t, "fixture", pane, closer),
        _ => return Err(2),
    }
    Ok(())
}

fn sweep() -> adapters::Status {
    let dir = sessions_dir();
    ta_tmux::lifecycle::sweep_closed(
        &dir,
        || {
            let registry = dir.with_file_name("registry");
            let out = native::core(&["sweep", registry.to_str()?])?.ok()?;
            Some(out.lines().map(|s| s.as_bytes().to_vec()).collect())
        },
        || {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
        },
    )
    .map_err(failed)
}

fn note(args: &[&str]) -> adapters::Status {
    let paths = Paths::from_env();
    let error = |e: notes::Error| {
        if let Some(msg) = e.message() {
            eprintln!("{msg}");
        }
        e.status()
    };
    match args {
        ["write", id, from_id, from_name, message_id, text, at] => {
            let at = (!at.is_empty()).then_some(*at);
            notes::write(
                &paths,
                id,
                &notes::NewNote {
                    from_id,
                    from_name,
                    message_id,
                    text,
                    at,
                },
            )
            .map_err(error)?;
        }
        ["read", id, through] => notes::mark_read(&paths, id, through).map_err(error)?,
        ["snapshot", id, after] => print!(
            "{}",
            notes::snapshot(&notes::unread(&paths, id, after).map_err(error)?)
        ),
        ["summary", id, name, after] => print!(
            "{}",
            notes::summary(&notes::unread(&paths, id, after).map_err(error)?, name)
        ),
        _ => return Err(2),
    }
    Ok(())
}

fn pane(t: &Tmux, args: &[&str]) -> ta_tmux::panes::Result<()> {
    use ta_core::names::{format_given_name, suggest_name};
    use ta_tmux::panes::{Env, Error, Panes};
    let mut p = Panes::new(t, adapters::Native("fixture"), Env::from_env("fixture", ""));
    match args {
        ["border-format"] => print!("{}", ta_tmux::labels::BORDER_FORMAT),
        ["self", from, mode] => {
            p.env.from_pane = from.to_string();
            println!("{}", p.self_pane(mode)?);
        }
        ["auto-name", id, flag] => println!("{}", p.auto_name(id, *flag == "quiet")?),
        ["set-name", id, name] => p.set_name(id, name)?,
        ["rename", id, name] => println!("{}", p.rename_locked(id, name)?),
        ["clear", id] => p.clear_agent(id, false)?,
        ["set-peers", id, peers] => p.set_peers(id, peers)?,
        ["add-peer", id, peer] => p.add_peer(id, peer)?,
        ["refresh"] => p.refresh_labels(true)?,
        ["verify", id] => p.verify_resume_shell(id)?,
        ["hint", kind, name, sid, role] => {
            if let Some(hint) = p.top_level_resume_hint(kind, name, sid, role) {
                print!("{hint}");
            }
        }
        ["descendant", id, parent] if p.pane_is_descendant(id, parent, "") => (),
        ["format", kind, dir, given, exact, format] => {
            let name =
                format_given_name(kind, dir, &p.env.home, given, *exact == "1", Some(format))
                    .map_err(|e| Error::Die(e.to_string()))?;
            println!("{name}");
        }
        ["suggest", id, taken @ ..] => {
            let path = t
                .run(&["display-message", "-p", "-t", id, "#{pane_current_path}"])
                .map_err(|_| Error::Fail)?;
            let dir = String::from_utf8_lossy(&path.stdout);
            let kind = native::name_kind(t, id);
            let name = suggest_name(&kind, dir.trim_end_matches('\n'), &p.env.home, taken);
            println!("{name}");
        }
        _ => return Err(Error::Fail),
    }
    Ok(())
}

fn build(agent: &str, mode: &str, sid: &str, resume: bool) -> adapters::Status {
    let report = crate::self_exe::self_argv("tmux-agent-report");
    use super::start::launch::{host::Host, shell::Ctx};
    use ta_core::launch::{build_agent_command, LaunchError, LaunchMode, LaunchRequest};
    let cx = Ctx::new(
        std::env::var_os("TMUX_AGENTS_CODEX_HOMES").unwrap_or_default(),
        false,
    );
    let request = LaunchRequest {
        agent: agent.as_ref(),
        launch_mode: if mode == "spawn" {
            LaunchMode::Spawn
        } else {
            LaunchMode::Start
        },
        sid: sid.as_ref(),
        resume,
        here: cx.here.as_os_str(),
        report: &report,
        codex_homes: &cx.codex_homes,
    };
    let launch = build_agent_command(&request, &mut Host(&cx)).map_err(|e| {
        if let LaunchError::Die(msg) = e {
            eprintln!("{msg}");
        }
        1
    })?;
    for arg in launch.argv {
        io::stdout().write_all(arg.as_bytes()).map_err(failed)?;
        io::stdout().write_all(&[0]).map_err(failed)?;
    }
    Ok(())
}

fn profile(args: &[&str]) -> Result<(), ()> {
    use super::chain_profile::{self, scope};
    use std::io::Read;
    use ta_core::config::{active, profiles::ROLES};
    let error = |msg: String| eprintln!("{msg}");
    match args {
        ["root", pane] => {
            let (panes, records) = scope::snapshot()?;
            if let Some(root) = scope::Scope::new(&panes, &records).find_root(pane.as_bytes()) {
                io::stdout().write_all(&root.id).map_err(drop)?;
            }
        }
        ["validate"] => {
            let mut data = Vec::new();
            io::stdin().read_to_end(&mut data).map_err(drop)?;
            chain_profile::validate(&data).map_err(error)?;
        }
        ["select", name] => {
            if let Some(active) = chain_profile::select(name.as_ref()).map_err(error)? {
                io::stdout().write_all(&active.blob).map_err(drop)?;
            }
        }
        ["decode", blob] => {
            let data = active::decode(blob.as_bytes())
                .map_err(|msg| eprintln!("{}", String::from_utf8_lossy(&msg)))?;
            let mut out = io::stdout().lock();
            for field in [data.name, data.revision, data.codex_homes] {
                out.write_all(&field).map_err(drop)?;
                writeln!(out).map_err(drop)?;
            }
            for (role, row) in ROLES.into_iter().zip(data.rows) {
                let line = [role, &row.agent, &row.args, &row.source].join(&b'\t');
                out.write_all(&line).map_err(drop)?;
                writeln!(out).map_err(drop)?;
            }
        }
        _ => return Err(()),
    }
    Ok(())
}
