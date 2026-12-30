use super::peers::Adapter;
use crate::units::Outcome;
use std::{
    ffi::OsString,
    process::{ExitCode, Stdio},
};
use ta_tmux::{
    cmd::Tmux,
    panes::{Env, Error, Panes, Result},
};

const HOST: Adapter = Adapter("tmux-agents-open");
const USAGE: &str = "usage: tmux-agents open NAME [--from ME]";

pub fn run(args: &[OsString]) -> Outcome {
    let mut args = args.iter();
    let (mut name, mut from) = ("", "");
    while let Some(arg) = args.next() {
        match arg.to_str()? {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Some(ExitCode::SUCCESS);
            }
            "--from" => {
                let Some(value) = args.next().filter(|s| !s.is_empty()) else {
                    return HOST.finish(Err(Error::Die("--from needs a name".into())));
                };
                if !from.is_empty() {
                    return HOST.finish(Err(Error::Die("duplicate --from".into())));
                }
                from = value.to_str()?;
            }
            s if s.starts_with('-') => {
                return HOST.finish(Err(Error::Die(format!("unknown option: {s}"))))
            }
            s if name.is_empty() => name = s,
            _ => return HOST.finish(Err(Error::Die("expected one agent name".into()))),
        }
    }
    if name.is_empty() {
        eprintln!("{USAGE}");
        return Some(ExitCode::FAILURE);
    }
    let t = Tmux::from_env_or_plain();
    HOST.finish(open(&t, name, from))
}

pub(super) fn query(t: &Tmux, args: &[&str]) -> Result<String> {
    let out = t
        .command()
        .args(args)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|_| Error::Fail)?;
    if !out.status.success() {
        return Err(Error::Fail);
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .trim_end_matches('\n')
        .into())
}

fn open(t: &Tmux, name: &str, from: &str) -> Result<()> {
    let mut p = Panes::new(t, HOST, Env::from_env(HOST.0, from));
    if from.is_empty() {
        p.require_trusted_pane("")?
    }
    t.require_tmux().map_err(Error::Die)?;
    super::peers::native::ensure_ids(t).map_err(|_| Error::Fail)?;
    let caller = p.self_pane("")?;
    let pane = p.find_pane(name);
    if pane.is_empty() {
        return Err(Error::Die(format!("no agent named '{name}'")));
    }
    let show = |id: &str, fmt: &str| query(t, &["display-message", "-p", "-t", id, fmt]);
    for id in [&caller, &pane] {
        p.require_agent_pane(id)?;
        if show(id, "#{pane_dead}")? != "0" {
            return Err(Error::Die(format!("agent pane {id} is not live")));
        }
    }
    let session = show(&caller, "#{session_id}")?;
    let client = client_for(t, &session, from)?;
    let target = show(&pane, "#{session_name}")?;
    show_target(t, name, &pane, &client, &target)
}

fn client_for(t: &Tmux, session: &str, from: &str) -> Result<String> {
    let rows = query(
        t,
        &[
            "list-clients",
            "-F",
            "#{client_name}\t#{session_id}\t#{client_activity}",
        ],
    )?;
    let client = newest(&rows, session);
    if client.is_empty() {
        return Err(Error::Die(format!(
            "no client showing the session of '{from}'"
        )));
    }
    Ok(client.into())
}

fn show_target(t: &Tmux, name: &str, pane: &str, client: &str, target: &str) -> Result<()> {
    let prefix = ta_tmux::options::get(
        &mut ta_tmux::options::settings(Some(t)),
        "TMUX_AGENTS_PREFIX",
        "@tmux_agents_session_prefix",
        "agents",
    );
    if target.starts_with(&format!("{}-", prefix.to_string_lossy())) {
        popup(t, name, pane, client)?;
        println!("opened {name} in a popup");
    } else {
        query(t, &["switch-client", "-c", client, "-t", pane])?;
        query(
            t,
            &[
                "display-message",
                "-c",
                client,
                "-d",
                "4000",
                &format!("jumped to {name} · prefix + L to go back"),
            ],
        )?;
        println!("opened {name}");
    }
    Ok(())
}

fn newest<'a>(rows: &'a str, session: &str) -> &'a str {
    let mut latest = None;
    let mut client = "";
    for row in rows.lines() {
        let mut fields = row.split('\t');
        let name = fields.next().unwrap_or_default();
        if fields.next() != Some(session) {
            continue;
        }
        let activity = fields
            .next()
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or_default();
        if latest.is_none_or(|last| activity > last) {
            latest = Some(activity);
            client = name
        }
    }
    client
}

fn popup(t: &Tmux, name: &str, pane: &str, client: &str) -> Result<()> {
    let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let argv = crate::self_exe::self_argv("tmux-agents");
    let words: Vec<_> = argv.iter().map(|w| quote(&w.to_string_lossy())).collect();
    let viewer = format!(
        "{} --view {} {} window sub",
        words.join(" "),
        quote(pane),
        quote(client)
    );
    let title = format!(" {name}  (prefix + d: back to the list) ");
    let popup = format!(
        "tmux display-popup -c {} -E -w 90% -h 90% -T {} {}",
        quote(client),
        quote(&title),
        quote(&viewer)
    );
    query(t, &["run-shell", "-b", &popup]).map(drop)
}
