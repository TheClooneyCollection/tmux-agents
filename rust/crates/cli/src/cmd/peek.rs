use super::arguments::messaging as cli;
use super::peers::{shell, wrapper, Adapter};
use crate::units::Outcome;
use std::{
    ffi::OsString,
    io::Write,
    process::{Command, ExitCode, Stdio},
};
use ta_tmux::{
    cmd::Tmux,
    panes::{Env, Error, Panes, Result},
};
const HOST: Adapter = Adapter("tmux-peek");

pub fn run(args: &[OsString]) -> Outcome {
    let offset = if args.first().is_some_and(|s| s == "--from") {
        2
    } else {
        0
    };
    let mut words = args[..offset.min(args.len())].to_vec();
    let target = args.get(offset).map_or(Some(""), |a| a.to_str())?;
    if !matches!(target, "-h" | "--help" | "") {
        words.push("--".into())
    }
    if !target.is_empty() {
        words.extend_from_slice(&args[offset..args.len().min(offset + 2)])
    }
    if words.iter().any(|a| a.to_str().is_none()) {
        return None;
    }
    let m = match super::arguments::parse(
        cli::peek().override_help("usage: tmux-peek [--from ME] <name> [lines]  (default 40)"),
        &words,
    ) {
        Ok(m) => m,
        Err(code) => return Some(code),
    };
    let from = cli::last(&m, "from");
    let target = cli::last(&m, "NAME");
    let lines = match cli::last(&m, "LINES") {
        "" => "40",
        s => s,
    };
    if !lines.bytes().all(|b| b.is_ascii_digit()) {
        return HOST.finish(Err(Error::Die("lines must be a number".into())));
    }
    if wrapper() {
        return screen(from, target, lines, None);
    }
    let tmux = Tmux::from_env_or_plain();
    let mut p = Panes::new(&tmux, HOST, Env::from_env(HOST.0, from));
    match resolve(&mut p, target) {
        Ok((pane, None)) => screen(from, target, lines, Some(&pane)),
        Ok((_, Some(peer))) => capture(&tmux, &peer, lines),
        Err(e) => HOST.finish(Err(e)),
    }
}

fn resolve(p: &mut Panes<Adapter>, target: &str) -> Result<(String, Option<String>)> {
    p.tmux.require_tmux().map_err(Error::Die)?;
    super::peers::native::ensure_ids(p.tmux).map_err(|_| Error::Fail)?;
    let pane = p.self_pane("")?;
    let mut peer = p.find_pane(target);
    if target.starts_with('%') {
        peer = p.resolve_pane(target)?
    }
    if peer.is_empty() && !ta_core::names::is_target(target) && super::status::wrapped(target) {
        return Ok((pane, None));
    }
    if !peer.is_empty() && shell(p.tmux, &peer) {
        p.require_agent_pane(&pane)?;
        if !p.pane_is_descendant(&peer, &pane, "") {
            return Err(Error::Die(format!(
                "'{target}' is not your descendant shell"
            )));
        }
    } else {
        peer = p.resolve_peer(&pane, target)?
    }
    Ok((pane, Some(peer)))
}

fn screen(from: &str, target: &str, lines: &str, pane: Option<&str>) -> Outcome {
    let mut cmd = super::status::unit("mcp");
    if let Some(p) = pane {
        cmd.env("TMUX_PANE", p);
    }
    Some(ExitCode::from(
        cmd.args(["--screen", "peek", from, target, lines])
            .status()
            .ok()
            .and_then(|s| s.code())
            .unwrap_or(1) as u8,
    ))
}

fn capture(tmux: &Tmux, peer: &str, lines: &str) -> Outcome {
    let Ok(out) = tmux
        .command()
        .args(["capture-pane", "-p", "-J", "-t", peer, "-S", "-500"])
        .stderr(Stdio::inherit())
        .output()
    else {
        return Some(ExitCode::FAILURE);
    };
    let mut data = out.stdout;
    if let Some(last) = data
        .iter()
        .rposition(|c| !matches!(c, b' ' | b'\t' | b'\n'))
    {
        if let Some(n) = data[last..].iter().position(|c| *c == b'\n') {
            data.truncate(last + n + 1)
        } else {
            data.push(b'\n')
        }
    } else {
        data.clear()
    }
    let Ok(mut tail) = Command::new("tail")
        .args(["-n", lines])
        .stdin(Stdio::piped())
        .spawn()
    else {
        return Some(ExitCode::from(127));
    };
    let _ = tail.stdin.take().unwrap().write_all(&data);
    let status = tail
        .wait()
        .ok()
        .filter(|s| !s.success())
        .unwrap_or(out.status);
    Some(ExitCode::from(status.code().unwrap_or(1) as u8))
}
