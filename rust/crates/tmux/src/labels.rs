//! Peer links and border labels from `bin/lib.sh`: `get_peers`,
//! `set_peers`, `is_peer`, `add_peer`, `remove_peer`, `closed_names`,
//! `note_closed`, `resolve_peer` and `refresh_labels`, plus the `read` and
//! awk field rules the pane lookups share.

use crate::panes::{die, Error, Host, Panes, Result};

/// Pane border label: "name ⇄ peer1, peer2" on named panes, blank on others.
pub const BORDER_FORMAT: &str = "#{?#{@agent}, #[bold]#{@agent}#[nobold]#{?#{==:#{@shell},1},,#{?#{@peer_names}, ⇄ #{@peer_names}, (not connected)}} ,}";

/// Field `index` of an `IFS='|' read -r` into `count` variables.
pub(crate) fn read_field(line: &str, index: usize, count: usize) -> &str {
    let mut parts = line.splitn(count, '|');
    let field = parts.nth(index).unwrap_or("");
    if index + 1 < count {
        return field;
    }
    // bash drops one trailing delimiter when it leaves a single field.
    match field.strip_suffix('|') {
        Some(rest) if !rest.contains('|') => rest,
        _ => field,
    }
}

/// awk's strnum test: a field or `-v` value that looks like a number.
fn awk_number(s: &str) -> Option<f64> {
    let t = s.trim_matches([' ', '\t', '\n']);
    let body = t.strip_prefix(['+', '-']).unwrap_or(t);
    let (mantissa, exponent) = match body.find(['e', 'E']) {
        Some(at) => (&body[..at], Some(&body[at + 1..])),
        None => (body, None),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = |d: &str| d.bytes().all(|b| b.is_ascii_digit());
    let exp_ok = exponent.is_none_or(|e| {
        let e = e.strip_prefix(['+', '-']).unwrap_or(e);
        !e.is_empty() && digits(e)
    });
    let ok = digits(int) && digits(frac) && !(int.is_empty() && frac.is_empty());
    (ok && exp_ok).then(|| t.parse().ok()).flatten()
}

/// awk `$k == v`: numeric when both sides look numeric, else as strings.
pub(crate) fn awk_eq(field: &str, value: &str) -> bool {
    match (awk_number(field), awk_number(value)) {
        (Some(a), Some(b)) => a == b,
        _ => field == value,
    }
}

/// `case " $list " in *" $word "*)`.
fn has_word(list: &str, word: &str) -> bool {
    format!(" {list} ").contains(&format!(" {word} "))
}

impl<H: Host> Panes<'_, H> {
    /// The raw `@peers` of a pane, from the ask snapshot when there is one.
    fn raw_peers(&mut self, pane: &str) -> String {
        if let Some(snapshot) = self.snapshot() {
            if let Some(line) = snapshot.lines().find(|l| read_field(l, 0, 6) == pane) {
                return read_field(line, 5, 6).to_owned();
            }
            return self.host.get(pane, "@peers");
        }
        self.query(&["display-message", "-p", "-t", pane, "#{@peers}"], true)
    }

    /// `get_peers`: live, non-shell peer ids, pruning the rest.
    pub fn get_peers(&mut self, pane: &str) -> Vec<String> {
        let raw = self.raw_peers(pane);
        let mut live = Vec::new();
        for id in raw.split_whitespace() {
            if self.pane_alive(id) && !self.is_shell(id, false) && !self.is_shell(pane, false) {
                live.push(id.to_owned());
            }
        }
        let joined = live.join(" ");
        if joined != raw {
            // Inside `$(...)` errexit is off: a failed write is ignored.
            let _ = self.set_peers(pane, &joined);
        }
        live
    }

    pub fn set_peers(&mut self, pane: &str, peers: &str) -> Result<()> {
        if peers.is_empty() {
            let _ = self.host.set(pane, "@peers", None);
            return Ok(());
        }
        self.host.set(pane, "@peers", Some(peers))
    }

    pub fn is_peer(&mut self, pane: &str, peer: &str) -> bool {
        self.get_peers(pane).iter().any(|p| p == peer)
    }

    /// `add_peer`: the same identity is back, so drop it from `@closed`.
    pub fn add_peer(&mut self, pane: &str, peer: &str) -> Result<()> {
        let name = self.pane_agent_id(peer);
        let cur = self.closed_names(pane);
        if has_word(&cur, &name) {
            let rest: Vec<&str> = cur.split_whitespace().filter(|w| *w != name).collect();
            let rest = rest.join(" ");
            match rest.is_empty() {
                true => self.run(&["set-option", "-pu", "-t", pane, "@closed"], false),
                false => self.run(&["set-option", "-p", "-t", pane, "@closed", &rest], false),
            };
        }
        if self.is_peer(pane, peer) {
            return Ok(());
        }
        let mut peers = self.get_peers(pane).join(" ");
        if !peers.is_empty() {
            peers.push(' ');
        }
        peers.push_str(peer);
        self.set_peers(pane, &peers)
    }

    pub fn remove_peer(&mut self, pane: &str, peer: &str) -> Result<()> {
        let peers = self.get_peers(pane);
        let rest: Vec<&str> = peers
            .iter()
            .map(String::as_str)
            .filter(|p| *p != peer)
            .collect();
        let rest = rest.join(" ");
        self.set_peers(pane, &rest)
    }

    /// IDs of agents the user closed that `pane` was connected to.
    pub fn closed_names(&self, pane: &str) -> String {
        self.query(&["show-options", "-pqv", "-t", pane, "@closed"], true)
    }

    /// `note_closed`: before killing `pane`, tell each peer but `closer`
    /// that the user closed it.
    pub fn note_closed(&mut self, pane: &str, closer: &str) {
        let name = self.pane_agent_id(pane);
        if name.is_empty() {
            return;
        }
        for peer in self.get_peers(pane) {
            if peer == closer {
                continue;
            }
            let cur = self.closed_names(&peer);
            if has_word(&cur, &name) {
                continue;
            }
            let list = if cur.is_empty() {
                name.clone()
            } else {
                format!("{cur} {name}")
            };
            self.run(&["set-option", "-p", "-t", &peer, "@closed", &list], false);
        }
    }

    /// `resolve_peer`: `name` as a connected peer of `pane`.
    pub fn resolve_peer(&mut self, pane: &str, name: &str) -> Result<String> {
        if self.find_pane(name).is_empty() {
            for closed in self.closed_names(pane).split_whitespace() {
                if self.host.name_by_id(closed) == name {
                    return die(format!(
                        "'{name}' was closed by the user. Don't reopen it on your own; \
                         if the user asks for it back, tmux-spawn --resume {name} brings it back \
                         with its conversation. Otherwise, if you still need it, spawn a new \
                         sub agent and pass along any report paths it gave you."
                    ));
                }
            }
        }
        let id = self.resolve_pane(name)?;
        if !self.is_peer(pane, &id) {
            let label = self.label(pane);
            return die(format!("'{name}' is not connected to {label}. If that isn't you, pass --from <your name> (see tmux-peers)"));
        }
        Ok(id)
    }

    /// One tmux command; under `errexit` a failure ends `refresh_labels`.
    fn step(&self, args: &[&str], errexit: bool) -> Result<String> {
        let (ok, out) = self.run(args, false);
        if errexit && !ok {
            return Err(Error::Fail);
        }
        Ok(out)
    }

    /// `refresh_labels`: each named pane's peer names in `@peer_names`,
    /// and a border line only in windows that hold named panes. `errexit`
    /// is bash's `set -e` at the call site: the first failed tmux command
    /// stops the refresh with `Fail`.
    pub fn refresh_labels(&mut self, errexit: bool) -> Result<()> {
        let mut panes: Vec<String> = Vec::new();
        for (pane, _, fields) in self.pairs("@agent") {
            if fields == 2 && !panes.contains(&pane) {
                panes.push(pane);
            }
        }
        for id in panes {
            let names: Vec<String> = self
                .get_peers(&id)
                .into_iter()
                .map(|peer| match self.pane_name(&peer) {
                    n if n.is_empty() => peer,
                    n => n,
                })
                .collect();
            let names = names.join(", ");
            self.step(
                &["set-option", "-p", "-t", &id, "@peer_names", &names],
                errexit,
            )?;
        }
        let windows = self.step(&["list-windows", "-a", "-F", "#{window_id}"], errexit)?;
        let mut windows: Vec<&str> = windows.lines().collect();
        windows.sort_unstable();
        windows.dedup();
        for win in windows {
            self.border(win, errexit)?;
        }
        Ok(())
    }

    fn border(&self, win: &str, errexit: bool) -> Result<()> {
        let agents = self.step(&["list-panes", "-t", win, "-F", "#{@agent}"], errexit)?;
        let options = ["pane-border-status", "pane-border-format", "@agents_border"];
        if agents.bytes().any(|b| b != b'\n') {
            let values = ["top", BORDER_FORMAT, "1"];
            for (option, value) in options.iter().zip(values) {
                self.step(&["set-option", "-w", "-t", win, option, value], errexit)?;
            }
        } else if self.query(
            &["show-options", "-wqv", "-t", win, "@agents_border"],
            false,
        ) == "1"
        {
            for option in options {
                self.step(&["set-option", "-wu", "-t", win, option], errexit)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::panes::tests::{panes, server, tmux};
    use crate::panes::{Env, Error};
    use std::io;

    fn opt(server: &crate::panes::tests::Server, pane: &str, option: &str) -> String {
        tmux(server, &["show-options", "-pqv", "-t", pane, option])
    }

    fn set(server: &crate::panes::tests::Server, pane: &str, option: &str, value: &str) {
        tmux(server, &["set-option", "-p", "-t", pane, option, value]);
    }

    // names.sh: "connect a live peer reusing a closed name" and
    // "reconnected live peer is removed from closed references".
    #[test]
    fn names_reconnected_live_peer_is_removed_from_closed_references() -> io::Result<()> {
        let Some(server) = server("addpeer")? else {
            return Ok(());
        };
        let mut p = panes(&server, Env::default());
        set(&server, "%1", "@agent_id", "a000000000001");
        set(&server, "%0", "@closed", "before a000000000001 after");
        p.add_peer("%0", "%1").unwrap();
        assert_eq!(opt(&server, "%0", "@closed"), "before after");
        assert_eq!(opt(&server, "%0", "@peers"), "%1");
        p.add_peer("%0", "%1").unwrap();
        assert_eq!(opt(&server, "%0", "@peers"), "%1");
        set(&server, "%0", "@closed", "a000000000001");
        p.add_peer("%0", "%1").unwrap();
        assert_eq!(opt(&server, "%0", "@closed"), "");
        p.remove_peer("%0", "%1").unwrap();
        assert_eq!(opt(&server, "%0", "@peers"), "");
        Ok(())
    }

    // connect-list.sh: "deduplication and shell filtering": dead and shell
    // peers are pruned from @peers.
    #[test]
    fn connect_list_shell_filtering_prunes_peers() -> io::Result<()> {
        let Some(server) = server("prune")? else {
            return Ok(());
        };
        let mut p = panes(&server, Env::default());
        set(&server, "%0", "@peers", "%1  %9");
        assert_eq!(p.get_peers("%0"), ["%1"]);
        assert_eq!(opt(&server, "%0", "@peers"), "%1");
        set(&server, "%1", "@shell", "1");
        assert!(!p.is_peer("%0", "%1"));
        assert_eq!(opt(&server, "%0", "@peers"), "");
        Ok(())
    }

    // names.sh: "old name cannot be peeked", the closed-by-user answer and
    // the not-connected answer.
    #[test]
    fn names_resolve_peer_closed_and_unconnected() -> io::Result<()> {
        let Some(server) = server("peer")? else {
            return Ok(());
        };
        let mut p = panes(&server, Env::default());
        set(&server, "%0", "@agent", "me");
        set(&server, "%1", "@agent", "peer");
        p.host
            .records
            .borrow_mut()
            .insert("a0000000000aa".into(), "old-review".into());
        set(&server, "%0", "@closed", "a0000000000aa");
        let err = p.resolve_peer("%0", "old-review").unwrap_err();
        let Error::Die(message) = err else { panic!() };
        assert!(message.starts_with("'old-review' was closed by the user."));
        assert!(message.contains("tmux-spawn --resume old-review"));
        assert_eq!(
            p.resolve_peer("%0", "peer"),
            Err(Error::Die("'peer' is not connected to me (%0). If that isn't you, pass --from <your name> (see tmux-peers)".into()))
        );
        assert!(p.resolve_peer("%0", "gone").is_err());
        p.add_peer("%0", "%1").unwrap();
        assert_eq!(p.resolve_peer("%0", "peer"), Ok("%1".into()));
        Ok(())
    }

    // dismiss path behind names.sh "unreused closed name still warns".
    #[test]
    fn names_note_closed_tells_peers_but_the_closer() -> io::Result<()> {
        let Some(server) = server("closed")? else {
            return Ok(());
        };
        let mut p = panes(&server, Env::default());
        set(&server, "%1", "@agent_id", "a0000000000bb");
        set(&server, "%1", "@peers", "%0");
        set(&server, "%0", "@closed", "before");
        p.note_closed("%1", "");
        p.note_closed("%1", "");
        assert_eq!(opt(&server, "%0", "@closed"), "before a0000000000bb");
        set(&server, "%0", "@closed", "");
        p.note_closed("%1", "%0");
        assert_eq!(opt(&server, "%0", "@closed"), "");
        Ok(())
    }

    // names.sh: "peer border label follows rename", "own peer border label
    // survives"; borders only in windows with named panes.
    #[test]
    fn names_peer_border_label_follows_rename() -> io::Result<()> {
        let Some(server) = server("labels")? else {
            return Ok(());
        };
        let mut p = panes(&server, Env::default());
        set(&server, "%0", "@agent", "me");
        set(&server, "%1", "@agent", "claude-blog.example.io-1");
        p.add_peer("%0", "%1").unwrap();
        p.add_peer("%1", "%0").unwrap();
        p.refresh_labels(true).unwrap();
        assert_eq!(
            opt(&server, "%0", "@peer_names"),
            "claude-blog.example.io-1"
        );
        assert_eq!(opt(&server, "%1", "@peer_names"), "me");
        set(&server, "%0", "@agent", "renamed");
        p.refresh_labels(true).unwrap();
        assert_eq!(opt(&server, "%1", "@peer_names"), "renamed");
        let win = |o: &str| tmux(&server, &["show-options", "-wqv", "-t", "work:1", o]);
        assert_eq!(win("pane-border-status"), "top");
        assert_eq!(win("pane-border-format"), super::BORDER_FORMAT);
        assert_eq!(win("@agents_border"), "1");
        tmux(&server, &["set-option", "-pu", "-t", "%1", "@agent"]);
        p.refresh_labels(false).unwrap();
        assert_eq!(win("@agents_border"), "");
        assert_eq!(win("pane-border-status"), "");
        Ok(())
    }

    // ask_snapshot peers come from the snapshot's sixth field.
    #[test]
    fn names_ask_snapshot_peers() -> io::Result<()> {
        let Some(server) = server("snappeers")? else {
            return Ok(());
        };
        let mut p = panes(&server, Env::default());
        p.snapshot = Some("%0|a1|me|||%1\n".into());
        set(&server, "%0", "@peers", "%1");
        assert_eq!(p.get_peers("%0"), ["%1"]);
        set(&server, "%1", "@peers", "%0");
        assert_eq!(p.get_peers("%1"), ["%0"]);
        Ok(())
    }
}
