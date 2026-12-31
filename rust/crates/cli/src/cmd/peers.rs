pub(super) use crate::adapters::{native, Native as Adapter};

use crate::{
    adapters::ports::{finish, with_ports},
    units::Outcome,
};
use std::{ffi::OsString, fmt::Write};
use ta_tmux::{
    panes::{Error, Result},
    ports::{Output, Ports, Tmux as Session},
};

pub(super) use crate::adapters::ports::{shell, wrapper};
const HOST: Adapter = Adapter("tmux-peers");
pub fn run(args: &[OsString]) -> Outcome {
    use super::arguments::{self, value};
    let m = match arguments::parse(arguments::peers(), args) {
        Ok(m) => m,
        Err(code) => return Some(code),
    };
    let from = value(&m, "from");
    let ids = m.get_flag("ids");
    let me = m.get_flag("me");
    let refresh = m.get_flag("refresh");
    finish(
        HOST,
        with_ports(HOST, from, |ports| peers(ports, from, ids, me, refresh)),
    )
}
fn peers(ports: &mut Ports, from: &str, ids: bool, me: bool, refresh: bool) -> Result<Output> {
    if !refresh && ports.wrapper() {
        return wrapped(ports, from, ids, me);
    }
    let p = &mut *ports.tmux;
    let implicit = from.is_empty();
    if !refresh && me && implicit {
        p.require_trusted()?
    }
    p.require()?;
    if refresh {
        p.refresh()?;
        return Ok(Output::default());
    }
    let pane = p.identify("locator")?;
    let mut name = p.name(&pane);
    if p.shell(&pane) {
        return Ok(text(format!(
            "{}\n",
            if name.is_empty() { &pane } else { &name }
        )));
    }
    if name.is_empty() {
        if !p.trusted() {
            return Ok(text(format!("This pane ({pane}) has no name and no connections.\nAsk the user to run tmux-connect (or prefix + A) to connect it.\n")));
        }
        name = p
            .auto_name(&pane)
            .map_err(|_| Error::Die(format!("couldn't give pane {pane} a name")))?;
    }
    if me {
        return Ok(text(format!("{name}\n")));
    }
    let suffix = if ids {
        format!(" ID {}", p.id(&pane))
    } else {
        String::new()
    };
    let mut header = format!("you: {name} ({pane}){suffix}\n");
    if implicit && !p.trusted() {
        header.push_str("warning: this comes from $TMUX_PANE, which isn't pinned. Verify the name and pass --from ME.\n");
    }
    let peers = p.peers(&pane);
    closed(p, &pane, &peers, ids, &mut header);
    let Ok(extra) = extra(ports, &pane, ids) else {
        return Ok(Output {
            code: 1,
            stdout: header.into_bytes(),
        });
    };
    table(ports, header, &peers, &extra, ids)
}
fn wrapped(ports: &Ports, from: &str, ids: bool, me: bool) -> Result<Output> {
    let output = ports.tmux.wrapper_peers(&["", from, flag(ids), flag(me)])?;
    let (first, extra) = output.split_once('\n').unwrap_or((&output, ""));
    let header = format!("{first}\n");
    if me {
        return Ok(text(header));
    }
    table(ports, header, &[], extra, ids)
}
fn text(s: String) -> Output {
    Output {
        code: 0,
        stdout: s.into_bytes(),
    }
}

fn closed(p: &mut dyn Session, pane: &str, peers: &[String], ids: bool, header: &mut String) {
    let closed = p.closed(pane);
    if closed.is_empty() {
        return;
    }
    let live: Vec<_> = peers.iter().map(|peer| p.name(peer)).collect();
    let mut labels = Vec::new();
    for id in closed.split_ascii_whitespace() {
        let mut label = p.name_by_id(id);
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
        let _ = writeln!(
            header,
            "closed by user: {} (reopen only if the user asks: tmux-spawn --resume NAME)",
            labels.join(", ")
        );
    }
}

fn flag(b: bool) -> &'static str {
    if b {
        "1"
    } else {
        "0"
    }
}

fn extra(ports: &Ports, pane: &str, ids: bool) -> Result<String> {
    let dir = ports.state_root().join("registry");
    for path in ports.fs.entries(&dir) {
        let Some(name) = path.file_name() else {
            continue;
        };
        let name = name.to_string_lossy();
        if !name.starts_with('a')
            || !name.ends_with(".json")
            || name.chars().count() != 18
            || !ports.fs.is_file(&path)
        {
            continue;
        }
        let Ok(bytes) = ports.fs.read(&path) else {
            continue;
        };
        let Ok(s) = String::from_utf8(bytes) else {
            continue;
        };
        if marked(&s, "\"address\"", "\"unix:") && marked(&s, "\"alive\"", "true") {
            return ports.tmux.wrapper_peers(&[pane, "", flag(ids), "0"]);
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

fn table(
    ports: &Ports,
    mut header: String,
    peers: &[String],
    extra: &str,
    ids: bool,
) -> Result<Output> {
    if peers.is_empty() && extra.is_empty() {
        header.push_str("peers: none\n");
        return Ok(text(header));
    }
    let p = &*ports.tmux;
    let mut rows = String::from(if ids { "ID\t" } else { "" });
    rows.push_str("NAME\tPANE\tCOMMAND\tWHERE\n");
    for peer in peers {
        if ids {
            rows.push_str(&format!("{}\t", p.id(peer)))
        }
        let command = p.command(peer);
        rows.push_str(&format!(
            "{}\t{peer}\t{command}\t{}\n",
            p.name(peer),
            p.location(peer)
        ));
    }
    if !extra.is_empty() {
        rows.push_str(extra);
        rows.push('\n')
    }
    let mut out = text(header);
    match ports
        .proc
        .filter("column", &["-t", "-s", "\t"], rows.as_bytes())
    {
        Ok(table) => {
            out.stdout.extend(table.stdout);
            out.code = u8::from(table.code != 0);
        }
        Err(_) => out.code = 1,
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_wrapper_query_fails() {
        with_ports(HOST, "", |ports| {
            assert!(matches!(ports.tmux.wrapper_peers(&[]), Err(Error::Fail)))
        });
    }
    use ta_testkit::Fake;
    #[test]
    fn failed_live_wrapper_lookup_preserves_the_local_header() {
        let mut fake = Fake::default();
        fake.tmux.caller = "%1".into();
        fake.tmux.add("%1", "main");
        let path = fake
            .ports()
            .state_root()
            .join("registry/a123456789abc.json");
        fake.system
            .files
            .get_mut()
            .insert(path, br#"{"address":"unix:test","alive":true}"#.to_vec());
        let out = peers(&mut fake.ports(), "main", false, false, false).unwrap();
        assert_eq!(out.code, 1);
        assert_eq!(out.stdout, b"you: main (%1)\n");
    }
    #[test]
    fn unpinned_me_fails_but_explicit_shell_prints_just_its_name() {
        let mut fake = Fake::default();
        fake.tmux.caller = "%1".into();
        fake.tmux.add("%1", "sh").shell = true;
        assert!(peers(&mut fake.ports(), "", false, true, false).is_err());
        assert!(fake.tmux.calls.borrow().is_empty());
        assert_eq!(
            peers(&mut fake.ports(), "sh", true, false, false)
                .unwrap()
                .stdout,
            b"sh\n"
        );
    }
    #[test]
    fn ids_and_closed_labels_skip_names_that_are_live_again() {
        let mut fake = Fake::default();
        fake.tmux.caller = "%1".into();
        fake.tmux.add("%1", "main").id = "a1".into();
        let peer = fake.tmux.add("%2", "worker");
        peer.id = "a2".into();
        peer.command = "codex".into();
        peer.location = "work".into();
        fake.tmux.peers.push("%2".into());
        fake.tmux.closed.insert("a3".into(), "worker".into());
        fake.tmux.closed.insert("a4".into(), "old".into());
        let out = peers(&mut fake.ports(), "main", true, false, false).unwrap();
        let s = String::from_utf8(out.stdout).unwrap();
        assert!(s.starts_with("you: main (%1) ID a1\nclosed by user: old [a4]"));
        assert!(!s.contains("a3"));
        assert!(s.ends_with("ID\tNAME\tPANE\tCOMMAND\tWHERE\na2\tworker\t%2\tcodex\twork\n"));
        assert_eq!(
            fake.system.calls.into_inner(),
            [["column", "-t", "-s", "\t"]]
        );
    }
    #[test]
    fn wrapper_me_and_refresh_take_different_routes() {
        let mut fake = Fake::default();
        fake.system
            .vars
            .insert("TMUX_AGENTS_SOCK".into(), "sock".into());
        fake.tmux.wrapper = Some("me\nother".into());
        assert_eq!(
            peers(&mut fake.ports(), "me", false, true, false)
                .unwrap()
                .stdout,
            b"me\n"
        );
        peers(&mut fake.ports(), "", false, false, true).unwrap();
        assert_eq!(fake.tmux.calls.borrow()[0], ["", "me", "0", "1"]);
        assert_eq!(fake.tmux.calls.borrow()[2], ["refresh"]);
    }
}
