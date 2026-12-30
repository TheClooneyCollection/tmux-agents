use super::peers::Adapter;
use crate::units::Outcome;
use std::{
    ffi::OsString,
    os::unix::ffi::{OsStrExt, OsStringExt},
    process::{Command, ExitCode, Stdio},
};
use ta_core::config::chain;
use ta_store::{identity::record_get, paths::Paths};
use ta_tmux::{
    cmd::Tmux,
    panes::{Env, Error, Host, Panes, Result},
};

const HOST: Adapter = Adapter("tmux-agents-role");

pub fn run(args: &[OsString]) -> Outcome {
    let args = args
        .iter()
        .map(|a| a.as_bytes().to_vec())
        .collect::<Vec<_>>();
    let fields = match chain::parse(b"role", &args) {
        Ok(v) => v,
        Err(msg) => return HOST.finish(Err(Error::Die(String::from_utf8(msg).ok()?))),
    };
    if fields[0] == b"help" {
        println!("usage: tmux-agents role ROLE [--from ME]");
        return Some(ExitCode::SUCCESS);
    }
    let role = std::str::from_utf8(&fields[1]).ok()?;
    let from = std::str::from_utf8(&fields[2]).ok()?;
    let tmux = Tmux::from_env_or_plain();
    let mut panes = Panes::new(&tmux, HOST, Env::from_env(HOST.0, from));
    HOST.finish(claim(&mut panes, role))
}

fn claim(p: &mut Panes<Adapter>, role: &str) -> Result<()> {
    let from = &p.env.from_pane;
    if from.is_empty() {
        p.require_trusted_pane("")?
    }
    p.tmux.require_tmux().map_err(Error::Die)?;
    if !from.is_empty() && !from.starts_with('%') && p.find_pane(from).is_empty() {
        return Err(Error::Die(format!("no agent named '{from}'")));
    }
    let pane = p.self_pane("")?;
    if p.trusted_pane() && pane != p.env.tmux_pane {
        return Err(Error::Die("can only claim your own pane role".into()));
    }
    if p.pane_name(&pane).is_empty() || display(p, &pane, "#{pane_dead}") == "1" {
        return Err(Error::Die("caller is not a live named agent".into()));
    }
    p.require_agent_pane(&pane)?;
    if !option(p, &pane, "@parent").is_empty() {
        return Err(Error::Die(
            "spawned helpers keep their assigned role".into(),
        ));
    }
    let current = option(p, &pane, "@role");
    if !current.is_empty() && current != role {
        return Err(Error::Die(format!("pane already has role '{current}'")));
    }
    let id = crate::adapters::ensure_agent_id(p.tmux, &pane, false)
        .ok_or_else(|| Error::Die("could not initialize agent identity".into()))?;
    if option(p, &pane, "@tracked") != "1" {
        crate::turn_state::work(&pane, "spawn", "idle", "")
            .map_err(|_| Error::Die("could not initialize agent tracking".into()))?;
        if !p
            .tmux
            .command()
            .args(["set-option", "-p", "-t", &pane, "@tracked", "1"])
            .status()
            .is_ok_and(|s| s.success())
        {
            return Err(Error::Fail);
        }
    }
    recover(p, &pane, &id)?;
    p.host.set(&pane, "@role", Some(role))?;
    println!("role: {role} (pane {pane})");
    Ok(())
}
fn display(p: &Panes<Adapter>, pane: &str, fmt: &str) -> String {
    query(p, &["display-message", "-p", "-t", pane, fmt])
}
fn option(p: &Panes<Adapter>, pane: &str, key: &str) -> String {
    query(p, &["show-option", "-pqv", "-t", pane, key])
}
fn query(p: &Panes<Adapter>, args: &[&str]) -> String {
    p.tmux
        .command()
        .args(args)
        .stderr(Stdio::inherit())
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim_end_matches('\n')
                .to_owned()
        })
        .unwrap_or_default()
}
fn recover(p: &Panes<Adapter>, pane: &str, id: &str) -> Result<()> {
    let dir = Paths::from_env().sessions_dir();
    let missing = |key: &str| record_get(&dir, id, key.as_bytes()).is_none_or(|v| v.is_empty());
    if !missing("kind") {
        return Ok(());
    }
    let mut host = Detection(p.tmux);
    let detected = ta_tmux::prompt::pane_agent_command(p.tmux, pane.as_ref(), true, &mut host)
        .unwrap_or_default();
    if detected.is_empty() {
        eprintln!("agent kind could not be detected; tracking initialized without kind");
        return Ok(());
    }
    let (kind, pid) = detected.split_once('|').unwrap_or((&detected, &detected));
    let save = |key: &str, value: &str| {
        crate::adapters::record_set(id, key.as_bytes(), value.as_bytes()).map_err(|_| Error::Fail)
    };
    if missing("name") {
        save("name", &p.pane_name(pane))?
    }
    if missing("dir") {
        save("dir", &display(p, pane, "#{pane_current_path}"))?
    }
    if missing("depth") {
        save("depth", "0")?
    }
    let args = Command::new("ps")
        .args(["-p", pid, "-o", "args="])
        .output()
        .map(|o| o.stdout)
        .unwrap_or_default();
    let (model, sid) = chain::process_fields(&args);
    if !model.is_empty() && missing("cli_args") {
        save("cli_args", &String::from_utf8_lossy(&model))?
    }
    if kind == "claude" && !sid.is_empty() && missing("id") {
        save("id", &String::from_utf8_lossy(&sid))?
    }
    save("kind", kind)
}

// Explicit role recovery follows the runtime uname and process tools used
// by process_codex_home, including when they describe another platform.
struct Detection<'a>(&'a Tmux);

impl ta_core::launch::ProcessHost for Detection<'_> {
    fn record_kind(&mut self, id: &str) -> String {
        record_get(&crate::adapters::sessions_dir(), id, b"kind")
            .map(|v| String::from_utf8_lossy(&v).into_owned())
            .unwrap_or_default()
    }
    fn codex_homes(&mut self) -> OsString {
        ta_tmux::options::codex_homes(Some(self.0), &mut ta_tmux::options::settings(Some(self.0)))
    }
    fn processes(&mut self) -> Option<String> {
        let out = Command::new("ps")
            .args(["-axo", "pid=,ppid=,comm="])
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }
    fn process_codex_home(&mut self, pid: &str) -> Option<OsString> {
        use ta_core::launch::{codex_home_from_environ, codex_home_from_ps};
        let os = Command::new("uname").arg("-s").output().ok()?;
        let value = match os.stdout.trim_ascii_end() {
            b"Linux" => {
                let out = Command::new("cat")
                    .arg(format!("/proc/{pid}/environ"))
                    .output()
                    .ok()?;
                codex_home_from_environ(&out.stdout)
            }
            b"Darwin" => {
                let out = Command::new("ps")
                    .args(["-E", "-p", pid, "-o", "command="])
                    .output()
                    .ok()?;
                codex_home_from_ps(&out.stdout)
            }
            _ => None,
        };
        value.map(OsString::from_vec)
    }
}
