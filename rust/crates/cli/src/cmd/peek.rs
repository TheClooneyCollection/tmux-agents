use super::arguments::messaging as cli;
use super::peers::Adapter;
use crate::{
    adapters::ports::{finish, with_ports},
    units::Outcome,
};
use std::ffi::OsString;
use ta_tmux::{
    panes::{Error, Result},
    ports::{Output, Ports, Tmux},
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
    finish(
        HOST,
        with_ports(HOST, from, |ports| peek(ports, from, target, lines)),
    )
}

fn peek(ports: &mut Ports, from: &str, target: &str, lines: &str) -> Result<Output> {
    if !lines.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::Die("lines must be a number".into()));
    }
    let args = ["--screen", "peek", from, target, lines];
    if ports.wrapper() {
        return ports.proc.screen(&args, None);
    }
    let (pane, peer) = resolve(ports.tmux, target)?;
    let Some(peer) = peer else {
        return ports.proc.screen(&args, Some(&pane));
    };
    let mut out = ports
        .tmux
        .capture(&["capture-pane", "-p", "-J", "-t", &peer, "-S", "-500"])?;
    trim(&mut out.stdout);
    let Ok(tail) = ports.proc.filter("tail", &["-n", lines], &out.stdout) else {
        return Ok(Output {
            code: 127,
            stdout: Vec::new(),
        });
    };
    out.stdout = tail.stdout;
    if tail.code != 0 {
        out.code = tail.code;
    }
    Ok(out)
}

fn resolve(p: &mut dyn Tmux, target: &str) -> Result<(String, Option<String>)> {
    p.require()?;
    let pane = p.identify("")?;
    let mut peer = p.find(target)?;
    if peer.is_empty() && !ta_core::names::is_target(target) && p.wrapped(target) {
        return Ok((pane, None));
    }
    if !peer.is_empty() && p.shell(&peer) {
        p.require_agent(&pane)?;
        if !p.descendant(&peer, &pane) {
            return Err(Error::Die(format!(
                "'{target}' is not your descendant shell"
            )));
        }
    } else {
        peer = p.resolve_peer(&pane, target)?
    }
    Ok((pane, Some(peer)))
}

fn trim(data: &mut Vec<u8>) {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use ta_testkit::Fake;
    #[test]
    fn stale_peer_link_does_not_grant_shell_access() {
        let mut fake = Fake::default();
        fake.tmux.caller = "%0".into();
        fake.tmux.add("%0", "main");
        fake.tmux.add("%1", "shell").shell = true;
        fake.tmux.peers.push("%1".into());
        let e = peek(&mut fake.ports(), "main", "shell", "2").unwrap_err();
        assert_eq!(e, Error::Die("'shell' is not your descendant shell".into()));
        assert!(fake.system.calls.borrow().is_empty());
        fake.tmux.panes.get_mut("%1").unwrap().parent = "%0".into();
        fake.tmux.capture.stdout = b"top\nline \n \t\n\n".to_vec();
        for target in ["shell", "%1"] {
            let out = peek(&mut fake.ports(), "main", target, "2").unwrap();
            assert_eq!(out.stdout, b"top\nline \n");
            assert_eq!(
                fake.tmux.calls.borrow().last().unwrap(),
                &["capture-pane", "-p", "-J", "-t", "%1", "-S", "-500"]
            );
            assert_eq!(
                fake.system.calls.borrow().last().unwrap(),
                &["tail", "-n", "2"]
            );
        }
    }
    #[test]
    fn wrapper_and_invalid_counts_never_contact_tmux() {
        let mut fake = Fake::default();
        fake.system
            .vars
            .insert("TMUX_AGENTS_SOCK".into(), "wrapper".into());
        assert!(peek(&mut fake.ports(), "me", "other", "-7").is_err());
        peek(&mut fake.ports(), "me", "other", "40").unwrap();
        assert_eq!(
            fake.system.calls.into_inner(),
            [["mcp", "--screen", "peek", "me", "other", "40"]]
        );
        assert!(fake.tmux.calls.borrow().is_empty());
    }
    #[test]
    fn failed_capture_keeps_status_and_trims_empty_screen() {
        let mut fake = Fake::default();
        fake.tmux.add("%2", "peer");
        fake.tmux.peers.push("%2".into());
        fake.tmux.capture = Output {
            code: 3,
            stdout: b"\n \n".to_vec(),
        };
        let out = peek(&mut fake.ports(), "me", "peer", "40").unwrap();
        assert_eq!(out.code, 3);
        assert!(out.stdout.is_empty());
    }
}
