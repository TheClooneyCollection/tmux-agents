pub(super) mod native;

use crate::units::Outcome;
use std::{
    env,
    ffi::OsString,
    io::Write,
    process::{Command, ExitCode, Stdio},
};
use ta_tmux::{
    cmd::Tmux,
    panes::{Env, Error, Host, Panes, Result},
};

pub(super) struct Adapter(pub &'static str);
impl Adapter {
    pub(super) fn command(&self, body: &str) -> Command {
        let mut cmd = Command::new("/bin/bash");
        cmd.arg("-c")
            .arg(format!("set -euo pipefail\n. \"${{0%/*}}/lib.sh\"\n{body}"))
            .arg(crate::fallback::bin_dir().join(self.0));
        cmd
    }
    pub(super) fn call(&self, body: &str, args: &[&str]) -> Result<String> {
        let out = self
            .command(body)
            .args(args)
            .stderr(Stdio::inherit())
            .output()
            .map_err(|_| Error::Fail)?;
        if !out.status.success() {
            return Err(Error::Fail);
        }
        Ok(String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_owned())
    }
    pub(super) fn finish(&self, result: Result<()>) -> Outcome {
        match result {
            Ok(()) => Some(ExitCode::SUCCESS),
            Err(e) => {
                if let Error::Die(s) = e {
                    eprintln!("{}: {s}", self.0)
                }
                Some(ExitCode::FAILURE)
            }
        }
    }
}
impl Host for Adapter {
    fn set(&mut self, p: &str, k: &str, v: Option<&str>) -> Result<()> {
        match v {
            Some(v) => crate::adapters::agent_set(p, &[k, v]),
            None => crate::adapters::agent_unset_quiet(p, &[k]),
        }
        .map_err(|_| Error::Fail)
    }
    fn get(&mut self, p: &str, k: &str) -> String {
        match native::registry_get(p, k) {
            Some(got) => got.unwrap_or_default(),
            None => self
                .call(r#"registry get "$@""#, &[p, k])
                .unwrap_or_default(),
        }
    }
    fn ensure_id(&mut self, p: &str) -> Result<()> {
        match native::tmux() {
            Some(t) => native::ensure_id(&t, p).map_err(|()| Error::Fail),
            None => self
                .call(r#"ensure_agent_ids; ensure_agent_id "$1""#, &[p])
                .map(drop),
        }
    }
    fn name_kind(&mut self, p: &str) -> String {
        match native::tmux() {
            Some(t) => native::name_kind(&t, p),
            None => self
                .call(r#"pane_name_kind "$1""#, &[p])
                .unwrap_or_default(),
        }
    }
    fn name_by_id(&mut self, id: &str) -> String {
        match native::tmux() {
            Some(t) => native::name_by_id(&t, id),
            None => self
                .call(r#"agent_name_by_id "$1""#, &[id])
                .unwrap_or_default(),
        }
    }
    fn pause(&mut self) {
        native::pause()
    }
}
pub(super) fn wrapper() -> bool {
    env::var_os("TMUX_AGENTS_SOCK").is_some_and(|s| !s.is_empty())
}
pub(super) fn shell(tmux: &Tmux, p: &str) -> bool {
    tmux.run(&["show-option", "-pqv", "-t", p, "@shell"])
        .is_ok_and(|o| o.stdout == b"1\n")
}
const HOST: Adapter = Adapter("tmux-peers");
pub fn run(args: &[OsString]) -> Outcome {
    let mut args = args.iter();
    let (mut from, mut ids, mut me, mut refresh) = ("", false, false, false);
    while let Some(arg) = args.next() {
        match arg.to_str()? {
            "--from" => {
                from = match args.next() {
                    Some(s) => s.to_str()?,
                    None => return Some(ExitCode::FAILURE),
                }
            }
            "--me" => me = true,
            "--ids" => ids = true,
            "--refresh" => refresh = true,
            "-h" | "--help" => {
                println!("usage: tmux-peers [--from ME] [--me] [--ids] [--refresh]");
                return Some(ExitCode::SUCCESS);
            }
            s => return HOST.finish(Err(Error::Die(format!("unknown option: {s}")))),
        }
    }
    if !refresh && wrapper() {
        return HOST.finish(wrapped(from, ids, me));
    }
    let tmux = Tmux::from_env().ok()?;
    let mut panes = Panes::new(&tmux, HOST, Env::from_env(HOST.0, from));
    HOST.finish(local(&mut panes, ids, me, refresh))
}

fn local(p: &mut Panes<Adapter>, ids: bool, me: bool, refresh: bool) -> Result<()> {
    let implicit = p.env.from_pane.is_empty();
    if !refresh && me && implicit {
        p.require_trusted_pane("")?
    }
    p.tmux.require_tmux().map_err(Error::Die)?;
    if refresh {
        return p.refresh_labels(true);
    }
    native::ensure_ids(p.tmux).map_err(|()| Error::Fail)?;
    let pane = p.self_pane("locator")?;
    let mut name = p.pane_name(&pane);
    if shell(p.tmux, &pane) {
        println!("{}", if name.is_empty() { &pane } else { &name });
        return Ok(());
    }
    if name.is_empty() {
        if !p.trusted_pane() {
            println!("This pane ({pane}) has no name and no connections.");
            println!("Ask the user to run tmux-connect (or prefix + A) to connect it.");
            return Ok(());
        }
        name = p
            .auto_name(&pane, false)
            .map_err(|_| Error::Die(format!("couldn't give pane {pane} a name")))?;
    }
    if me {
        println!("{name}");
        return Ok(());
    }
    let suffix = if ids {
        format!(" ID {}", p.pane_agent_id(&pane))
    } else {
        String::new()
    };
    println!("you: {name} ({pane}){suffix}");
    if implicit && !p.trusted_pane() {
        println!("warning: this comes from $TMUX_PANE, which isn't pinned. Verify the name and pass --from ME.");
    }
    let peers = p.get_peers(&pane);
    closed(p, &pane, &peers, ids);
    let extra = extra(&pane, ids)?;
    table(Some(p), &peers, &extra, ids)
}

fn closed(p: &mut Panes<Adapter>, pane: &str, peers: &[String], ids: bool) {
    let closed = p.closed_names(pane);
    if closed.is_empty() {
        return;
    }
    let live: Vec<_> = peers.iter().map(|peer| p.pane_name(peer)).collect();
    let mut labels = Vec::new();
    for id in closed.split_ascii_whitespace() {
        let mut label = p.host.name_by_id(id);
        if label.is_empty() {
            label = "unknown agent".into()
        }
        if live.contains(&label) {
            continue;
        }
        if ids {
            label.push_str(&format!(" [{id}]"))
        }
        labels.push(label);
    }
    if !labels.is_empty() {
        println!(
            "closed by user: {} (reopen only if the user asks: tmux-spawn --resume NAME)",
            labels.join(", ")
        );
    }
}

fn wrapped(from: &str, ids: bool, me: bool) -> Result<()> {
    let output = wrapper_peers(&["", from, flag(ids), flag(me)])?;
    let (first, extra) = output.split_once('\n').unwrap_or((&output, ""));
    println!("{first}");
    if me {
        return Ok(());
    }
    table(None, &[], extra, ids)
}
/// `agents_core wrapper-peers PANE SENDER IDS ONLY_ME`.
fn wrapper_peers(args: &[&str]) -> Result<String> {
    let mut argv = vec!["wrapper-peers"];
    argv.extend_from_slice(args);
    let native = native::core(&argv);
    // Discovery starts on either route; suites tell it from other core calls.
    crate::trace::record("core.wrapper-peers", native.is_some());
    match native {
        Some(out) => out.map_err(|()| Error::Fail),
        None => HOST.call(r#"agents_core wrapper-peers "$@""#, args),
    }
}
fn flag(b: bool) -> &'static str {
    if b {
        "1"
    } else {
        "0"
    }
}

fn extra(pane: &str, ids: bool) -> Result<String> {
    let dir = ta_store::paths::Paths::from_env()
        .state_root()
        .join("registry");
    for entry in dir.read_dir().into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with('a')
            || !name.ends_with(".json")
            || name.chars().count() != 18
            || !entry.path().is_file()
        {
            continue;
        }
        let Ok(s) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        if marked(&s, "\"address\"", "\"unix:") && marked(&s, "\"alive\"", "true") {
            return wrapper_peers(&[pane, "", flag(ids), "0"]);
        }
    }
    Ok(String::new())
}
fn marked(s: &str, key: &str, value: &str) -> bool {
    s.match_indices(key).any(|(i, _)| {
        s[i + key.len()..]
            .trim_start()
            .strip_prefix(':')
            .is_some_and(|v| v.trim_start().starts_with(value))
    })
}

fn table(p: Option<&Panes<Adapter>>, peers: &[String], extra: &str, ids: bool) -> Result<()> {
    if peers.is_empty() && extra.is_empty() {
        println!("peers: none");
        return Ok(());
    }
    let mut rows = String::from(if ids { "ID\t" } else { "" });
    rows.push_str("NAME\tPANE\tCOMMAND\tWHERE\n");
    if let Some(p) = p {
        for peer in peers {
            if ids {
                rows.push_str(&format!("{}\t", p.pane_agent_id(peer)))
            }
            let command = native::agent_command(p.tmux, peer);
            rows.push_str(&format!(
                "{}\t{peer}\t{command}\t{}\n",
                p.pane_name(peer),
                p.pane_location(peer)
            ));
        }
    }
    if !extra.is_empty() {
        rows.push_str(extra);
        rows.push('\n')
    }
    let mut child = Command::new("column")
        .args(["-t", "-s", "\t"])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|_| Error::Fail)?;
    let written = child.stdin.take().unwrap().write_all(rows.as_bytes());
    if child.wait().is_ok_and(|s| s.success()) && written.is_ok() {
        Ok(())
    } else {
        Err(Error::Fail)
    }
}
