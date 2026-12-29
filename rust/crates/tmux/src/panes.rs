//! Pane lookup and naming from `bin/lib.sh`: `pane_name`,
//! `require_agent_pane`, `pane_location`, `find_pane`, `self_pane`,
//! `trusted_pane`, `auto_name`, `set_name`, `resolve_pane` and `label`.
//!
//! Registry writes, agent IDs, naming kinds and record names belong to other
//! units, so they come in through [`Host`]. `die` becomes [`Error::Die`]
//! with the message and no program prefix; a silent `return 1` is
//! [`Error::Fail`].

use crate::cmd::Tmux;
use std::io::Write;
use std::process::Stdio;
use ta_core::ids::valid_agent_id;
use ta_core::names::{is_target, suggest_name, valid_name};

use crate::labels::{awk_eq, read_field};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// `die`: the caller prints `<program>: <message>` and exits 1.
    Die(String),
    /// A plain `return 1`, nothing printed.
    Fail,
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn die<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::Die(message.into()))
}

/// What these helpers need from the registry and identity units.
pub trait Host {
    /// `agent_set pane option value`, or `agent_unset pane option` for
    /// `None`. Callers discard unset failures, as `2>/dev/null || true`
    /// does, so an unset should not print.
    fn set(&mut self, pane: &str, option: &str, value: Option<&str>) -> Result<()>;
    /// `registry get pane option`, for a pane the ask snapshot lacks.
    fn get(&mut self, pane: &str, option: &str) -> String;
    /// `ensure_agent_ids` then `ensure_agent_id pane`.
    fn ensure_id(&mut self, pane: &str) -> Result<()>;
    /// `pane_name_kind`.
    fn name_kind(&mut self, pane: &str) -> String;
    /// `agent_name_by_id`: the live label, else the record's name.
    fn name_by_id(&mut self, aid: &str) -> String;
    /// The random 0 to 0.49 s back-off between `auto_name` attempts.
    fn pause(&mut self);
}

/// The environment these helpers read. Unset and empty are the same here,
/// as every bash read is `${VAR:-}` or `${VAR-}` inside a non-empty test.
#[derive(Debug, Default, Clone)]
pub struct Env {
    /// `basename "$0"`.
    pub program: String,
    /// `FROM_PANE`, the parsed `--from`.
    pub from_pane: String,
    pub tmux_pane: String,
    pub tmux: String,
    pub agents_id: String,
    pub pinned: String,
    pub claudecode: String,
    pub codex_thread_id: String,
    pub home: String,
}

impl Env {
    pub fn from_env(program: &str, from_pane: &str) -> Self {
        let var = |name| std::env::var(name).unwrap_or_default();
        Self {
            program: program.to_owned(),
            from_pane: from_pane.to_owned(),
            tmux_pane: var("TMUX_PANE"),
            tmux: var("TMUX"),
            agents_id: var("TMUX_AGENTS_ID"),
            pinned: var("TMUX_AGENTS_PINNED"),
            claudecode: var("CLAUDECODE"),
            codex_thread_id: var("CODEX_THREAD_ID"),
            home: var("HOME"),
        }
    }
}

pub struct Panes<'a, H: Host> {
    pub tmux: &'a Tmux,
    pub host: H,
    pub env: Env,
    /// `ask_snapshot`: `pane|id|name|mission|requester|peers` lines.
    pub snapshot: Option<String>,
}

impl<'a, H: Host> Panes<'a, H> {
    pub fn new(tmux: &'a Tmux, host: H, env: Env) -> Self {
        Self {
            tmux,
            host,
            env,
            snapshot: None,
        }
    }

    /// Status and `$(...)` stdout of one tmux command. `quiet` is
    /// `2>/dev/null`; otherwise tmux's stderr reaches ours.
    pub(crate) fn run(&self, args: &[&str], quiet: bool) -> (bool, String) {
        let err = if quiet {
            Stdio::null()
        } else {
            Stdio::inherit()
        };
        let mut cmd = self.tmux.command();
        let out = cmd.args(args).stdin(Stdio::null()).stderr(err).output();
        let Ok(out) = out else {
            return (false, String::new());
        };
        let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.truncate(text.trim_end_matches('\n').len());
        (out.status.success(), text)
    }

    pub(crate) fn query(&self, args: &[&str], quiet: bool) -> String {
        self.run(args, quiet).1
    }

    pub(crate) fn snapshot(&self) -> Option<&str> {
        self.snapshot.as_deref().filter(|s| !s.is_empty())
    }

    /// `pane_alive`: display-message succeeds for closed ids, so list.
    pub fn pane_alive(&self, pane: &str) -> bool {
        let panes = self.query(&["list-panes", "-a", "-F", "#{pane_id}"], false);
        panes.lines().any(|p| p == pane)
    }

    pub fn pane_name(&self, pane: &str) -> String {
        self.query(&["display-message", "-p", "-t", pane, "#{@agent}"], true)
    }

    pub fn pane_agent_id(&self, pane: &str) -> String {
        self.query(&["display-message", "-p", "-t", pane, "#{@agent_id}"], true)
    }

    pub fn pane_location(&self, pane: &str) -> String {
        let fmt = "#{session_name}:#{window_index}.#{pane_index}";
        self.query(&["display-message", "-p", "-t", pane, fmt], true)
    }

    /// `tmux show-options -pqv -t pane @shell` is `1`.
    pub(crate) fn is_shell(&self, pane: &str, quiet: bool) -> bool {
        self.query(&["show-options", "-pqv", "-t", pane, "@shell"], quiet) == "1"
    }

    /// Plain shell panes may be inspected, but never get agent prompts.
    pub fn require_agent_pane(&self, pane: &str) -> Result<()> {
        if !self.is_shell(pane, true) {
            return Ok(());
        }
        let name = self.pane_name(pane);
        let shown = if name.is_empty() { pane } else { &name };
        die(format!("{shown} is a shell, not an agent"))
    }

    /// `list-panes -a -F '#{pane_id} #{<option>}'` as awk's `$1`, `$2`, NF.
    pub(crate) fn pairs(&self, option: &str) -> Vec<(String, String, usize)> {
        let fmt = format!("#{{pane_id}} #{{{option}}}");
        let out = self.query(&["list-panes", "-a", "-F", &fmt], false);
        out.lines()
            .map(|line| {
                let words: Vec<&str> = line.split_whitespace().collect();
                let word = |i: usize| words.get(i).copied().unwrap_or("").to_owned();
                (word(0), word(1), words.len())
            })
            .collect()
    }

    /// The id of the first pane named `name`, or empty.
    pub fn find_pane(&self, name: &str) -> String {
        if let Some(snapshot) = self.snapshot() {
            let hit = snapshot.lines().find(|l| read_field(l, 2, 4) == name);
            return hit.map_or_else(String::new, |l| read_field(l, 0, 4).to_owned());
        }
        let mut panes = self.pairs("@agent").into_iter();
        let hit = panes.find(|(_, n, _)| awk_eq(n, name));
        hit.map(|(pane, _, _)| pane).unwrap_or_default()
    }

    /// `trusted_pane`: reject stale pane numbers and inherited markers.
    pub fn trusted_pane(&self) -> bool {
        let env = &self.env;
        let socket = env.tmux.split(',').next().unwrap_or("");
        let pane = env.tmux_pane.as_bytes();
        let numbered =
            pane.len() > 1 && pane[0] == b'%' && pane[1..].iter().all(u8::is_ascii_digit);
        !socket.is_empty()
            && numbered
            && valid_agent_id(&env.agents_id)
            && self.pane_agent_id(&env.tmux_pane) == env.agents_id
    }

    pub fn require_trusted_pane(&self, who: &str) -> Result<()> {
        if self.trusted_pane() {
            return Ok(());
        }
        let who = if who.is_empty() { "ME" } else { who };
        die(format!(
            "untrusted pane: pass --from {who} or restart via tmux-agents start claude or tmux-agents start codex. Pre-upgrade clients need a restart for implicit identity."
        ))
    }

    /// `self_pane`: the pane this command acts for, `--from` (a name or
    /// pane id) else `TMUX_PANE`. `mode` is the bash `$1` (`locator`).
    pub fn self_pane(&mut self, mode: &str) -> Result<String> {
        let env = &self.env;
        let markers = [
            &env.agents_id,
            &env.pinned,
            &env.claudecode,
            &env.codex_thread_id,
        ];
        let marked = markers.iter().any(|m| !m.is_empty());
        if env.from_pane.is_empty() && mode != "locator" && marked {
            self.require_trusted_pane("")?;
        }
        let from = self.env.from_pane.clone();
        let pane = match from.is_empty() {
            true => self.env.tmux_pane.clone(),
            false => from.clone(),
        };
        if pane.is_empty() {
            return die("not inside a tmux pane (pass --from <your name>)");
        }
        // bash looks up $FROM_PANE here, even when the pane came from
        // TMUX_PANE.
        let pane = match pane.starts_with('%') {
            true => pane,
            false => self.self_by_name(&from)?,
        };
        if !self.pane_alive(&pane) {
            return die(format!("pane {pane} no longer exists"));
        }
        Ok(pane)
    }

    /// The named `--from` branch of `self_pane`.
    fn self_by_name(&mut self, from: &str) -> Result<String> {
        let pane = self.find_pane(from);
        if !pane.is_empty() {
            return Ok(pane);
        }
        let mine = self.env.tmux_pane.clone();
        let open = !mine.is_empty();
        if self.trusted_pane() && open && self.pane_alive(&mine) && self.pane_name(&mine).is_empty()
        {
            return match self.auto_name(&mine, false) {
                Err(Error::Fail) => die(format!("couldn't give pane {mine} a name")),
                result => result.map(|_| mine),
            };
        }
        if self.trusted_pane() && open && !self.pane_name(&mine).is_empty() {
            let me = self.pane_name(&mine);
            return die(format!(
                "no agent named '{from}'; you are {me} (pass --from {me})"
            ));
        }
        die(format!("no agent named '{from}'"))
    }

    /// `auto_name`: give an unnamed pane `<command>-<dir>-<N>` and return
    /// it, telling stderr unless `quiet`. A `set_name` refusal stays a
    /// `Die`, as bash exits there.
    pub fn auto_name(&mut self, pane: &str, quiet: bool) -> Result<String> {
        let mut name = String::new();
        for attempt in 1..=3 {
            let kind = self.host.name_kind(pane);
            let path_fmt = "#{pane_current_path}";
            let path = self.query(&["display-message", "-p", "-t", pane, path_fmt], false);
            let taken = self.query(&["list-panes", "-a", "-F", "#{@agent}"], false);
            let taken: Vec<&str> = taken.lines().collect();
            name = suggest_name(&kind, &path, &self.env.home, &taken);
            self.set_name(pane, &name)?;
            if self.holders(&name) <= 1 {
                break;
            }
            self.run(&["set-option", "-pu", "-t", pane, "@agent"], true);
            if attempt == 3 {
                return Err(Error::Fail);
            }
            self.host.pause();
        }
        let _ = self.refresh_labels(false);
        if !quiet {
            let program = &self.env.program;
            let note = format!(
                "{program}: this pane had no name, so it is now \"{name}\"; pass --from {name} from now on\n"
            );
            let _ = std::io::stderr().write_all(note.as_bytes());
        }
        Ok(name)
    }

    /// How many distinct panes hold `name`.
    fn holders(&self, name: &str) -> usize {
        let mut seen: Vec<String> = Vec::new();
        for (pane, n, _) in self.pairs("@agent") {
            if awk_eq(&n, name) && !seen.contains(&pane) {
                seen.push(pane);
            }
        }
        seen.len()
    }

    /// `set_name`: refuse invalid names and names another pane holds.
    pub fn set_name(&mut self, pane: &str, name: &str) -> Result<()> {
        if !valid_name(name) {
            return die(format!(
                "invalid name '{name}' (use letters, digits, . _ ~ and -)"
            ));
        }
        let owner = self.find_pane(name);
        if !owner.is_empty() && owner != pane {
            return die(format!("name '{name}' is already used by pane {owner}"));
        }
        self.host.ensure_id(pane)?;
        self.host.set(pane, "@agent", Some(name))
    }

    /// `resolve_pane`: a name, pane id or numeric tmux target to a pane id.
    /// Anything else never reaches tmux, whose loose matching would find a
    /// window of that name.
    pub fn resolve_pane(&self, target: &str) -> Result<String> {
        let mut id = self.find_pane(target);
        if id.is_empty() {
            if !is_target(target) {
                return die(format!(
                    "no agent named '{target}' (it may have been closed or renamed; see tmux-peers)"
                ));
            }
            let args = ["display-message", "-p", "-t", target, "#{pane_id}"];
            let (ok, out) = self.run(&args, true);
            id = if ok { out } else { String::new() };
        }
        if id.is_empty() || !self.pane_alive(&id) {
            return die(format!("no pane named or targeted by '{target}'"));
        }
        Ok(id)
    }

    pub fn label(&self, pane: &str) -> String {
        let name = self.pane_name(pane);
        let name = if name.is_empty() { "unnamed" } else { &name };
        format!("{name} ({pane})")
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::io;
    use std::rc::Rc;

    /// A private tmux server, killed on drop.
    pub(crate) struct Server(pub(crate) Tmux, String);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.run(&["kill-server"]);
        }
    }

    /// `work` window 0 `main` holds %0; window 1 `blog.example.io` holds
    /// %1. None when tmux is missing.
    pub(crate) fn server(tag: &str) -> io::Result<Option<Server>> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let name = format!("ta-{tag}-{}-{nanos}", std::process::id());
        let client = Tmux::named(&name)?;
        match client.run(&["-V"]) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => assert!(result?.status.success()),
        }
        let server = Server(client, name);
        let out = server
            .0
            .command()
            .env("SHELL", "/bin/sh")
            .args(["-f", "/dev/null", "new-session", "-d", "-s", "work"])
            .args(["-n", "main", "-c", "/tmp", "exec cat", ";"])
            .args([
                "new-window",
                "-d",
                "-t",
                "work:1",
                "-n",
                "blog.example.io",
                "-c",
                "/tmp",
            ])
            .arg("exec cat")
            .output()?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(Some(server))
    }

    pub(crate) fn tmux(server: &Server, args: &[&str]) -> String {
        let out = server.0.checked(args).expect("tmux command");
        String::from_utf8(out).unwrap().trim_end().to_owned()
    }

    /// Writes options straight to tmux, as the registry's tmux side does.
    #[derive(Clone)]
    pub(crate) struct Fake {
        pub(crate) socket: Rc<Tmux>,
        pub(crate) records: Rc<RefCell<BTreeMap<String, String>>>,
        pub(crate) next_id: Rc<RefCell<u32>>,
    }

    impl Fake {
        fn tmux(&self, args: &[&str]) -> io::Result<Vec<u8>> {
            self.socket.checked(args)
        }
    }

    impl Host for Fake {
        fn set(&mut self, pane: &str, option: &str, value: Option<&str>) -> Result<()> {
            let result = match value {
                Some(v) => self.tmux(&["set-option", "-p", "-t", pane, option, v]),
                None => self.tmux(&["set-option", "-pu", "-t", pane, option]),
            };
            result.map(|_| ()).map_err(|_| Error::Fail)
        }
        fn get(&mut self, pane: &str, option: &str) -> String {
            let fmt = format!("#{{{option}}}");
            let out = self.tmux(&["display-message", "-p", "-t", pane, &fmt]);
            String::from_utf8(out.unwrap_or_default())
                .unwrap()
                .trim_end()
                .to_owned()
        }
        fn ensure_id(&mut self, pane: &str) -> Result<()> {
            if !self.get(pane, "@agent_id").is_empty() {
                return Ok(());
            }
            *self.next_id.borrow_mut() += 1;
            let aid = format!("a{:012x}", *self.next_id.borrow());
            self.set(pane, "@agent_id", Some(&aid))
        }
        fn name_kind(&mut self, _pane: &str) -> String {
            "claude".into()
        }
        fn name_by_id(&mut self, aid: &str) -> String {
            let out = self.tmux(&["list-panes", "-a", "-F", "#{pane_id} #{@agent_id}"]);
            let out = String::from_utf8(out.unwrap_or_default()).unwrap();
            let hit = out.lines().find_map(|l| l.strip_suffix(&format!(" {aid}")));
            match hit {
                Some(pane) => self.get(pane, "@agent"),
                None => self.records.borrow().get(aid).cloned().unwrap_or_default(),
            }
        }
        fn pause(&mut self) {}
    }

    pub(crate) fn panes<'a>(server: &'a Server, env: Env) -> Panes<'a, Fake> {
        let socket = Rc::new(Tmux::named(&server.1).unwrap());
        let fake = Fake {
            socket,
            records: Rc::default(),
            next_id: Rc::default(),
        };
        Panes::new(&server.0, fake, env)
    }

    fn named(server: &Server, pane: &str, name: &str) {
        tmux(server, &["set-option", "-p", "-t", pane, "@agent", name]);
    }

    fn died(result: Result<String>) -> String {
        match result {
            Err(Error::Die(message)) => message,
            other => panic!("expected die, got {other:?}"),
        }
    }

    // names.sh: "a closed agent's name fails", and the pin that a name never
    // falls through to tmux, which would match window "blog.example.io".
    #[test]
    fn names_closed_agents_name_fails_never_loose_target() -> io::Result<()> {
        let Some(server) = server("names")? else {
            return Ok(());
        };
        let p = panes(&server, Env::default());
        named(&server, "%1", "claude-blog.example.io-1");
        assert_eq!(
            tmux(
                &server,
                &["display", "-p", "-t", "blog.example.io", "#{pane_id}"]
            ),
            "%1"
        );
        assert_eq!(
            died(p.resolve_pane("blog.example.io-1")),
            "no agent named 'blog.example.io-1' (it may have been closed or renamed; see tmux-peers)"
        );
        assert!(p.resolve_pane("blog.example.io").is_err());
        assert!(p.find_pane("blog.example.io").is_empty());
        Ok(())
    }

    // names.sh: "a name with dots still works", "a pane id works",
    // "session:window.pane works", "a window number works (connect)".
    #[test]
    fn names_dots_pane_ids_and_numeric_targets_resolve() -> io::Result<()> {
        let Some(server) = server("targets")? else {
            return Ok(());
        };
        let p = panes(&server, Env::default());
        named(&server, "%1", "claude-blog.example.io-1");
        assert_eq!(p.resolve_pane("claude-blog.example.io-1"), Ok("%1".into()));
        assert_eq!(p.resolve_pane("%1"), Ok("%1".into()));
        assert_eq!(p.resolve_pane("work:1.0"), Ok("%1".into()));
        assert_eq!(p.resolve_pane("1"), Ok("%1".into()));
        assert_eq!(
            died(p.resolve_pane("%9")),
            "no pane named or targeted by '%9'"
        );
        assert_eq!(p.label("%1"), "claude-blog.example.io-1 (%1)");
        assert_eq!(p.label("%0"), "unnamed (%0)");
        assert_eq!(p.pane_location("%1"), "work:1.0");
        Ok(())
    }

    // live-names.sh: "connect by migrated name", "rename by live name",
    // "connect by renamed label" and the stale label that must not resolve.
    #[test]
    fn live_names_lookup_follows_the_live_label() -> io::Result<()> {
        let Some(server) = server("live")? else {
            return Ok(());
        };
        let mut p = panes(&server, Env::default());
        named(&server, "%1", "codex-project-original");
        assert_eq!(p.find_pane("codex-project-original"), "%1");
        p.set_name("%1", "codex-project-renamed").unwrap();
        let aid = p.pane_agent_id("%1");
        assert!(valid_agent_id(&aid));
        p.set_name("%1", "codex-project-renamed").unwrap();
        assert_eq!(p.pane_agent_id("%1"), aid);
        assert_eq!(p.resolve_pane("codex-project-renamed"), Ok("%1".into()));
        assert!(p.resolve_pane("codex-project-original").is_err());
        assert_eq!(
            p.set_name("%0", "codex-project-renamed"),
            Err(Error::Die(
                "name 'codex-project-renamed' is already used by pane %1".into()
            ))
        );
        assert_eq!(
            p.set_name("%0", "bad name"),
            Err(Error::Die(
                "invalid name 'bad name' (use letters, digits, . _ ~ and -)".into()
            ))
        );
        Ok(())
    }

    // ask_snapshot lookups read the snapshot's third field, never tmux.
    #[test]
    fn names_ask_snapshot_lookup() -> io::Result<()> {
        let Some(server) = server("snap")? else {
            return Ok(());
        };
        let mut p = panes(&server, Env::default());
        named(&server, "%1", "live-only");
        p.snapshot = Some("%0|a1|me|m|r|%1\n%1|a2|peer||\n".into());
        assert_eq!(p.find_pane("peer"), "%1");
        assert_eq!(p.find_pane("live-only"), "");
        assert_eq!(read_field("a|b|c|", 2, 3), "c");
        assert_eq!(read_field("a|b|c|d|", 1, 2), "b|c|d|");
        Ok(())
    }

    fn pinned(server: &Server, aid: &str) -> Env {
        tmux(server, &["set-option", "-p", "-t", "%0", "@agent_id", aid]);
        Env {
            program: "tmux-peers".into(),
            tmux: "/tmp/sock,1,0".into(),
            tmux_pane: "%0".into(),
            agents_id: aid.into(),
            ..Env::default()
        }
    }

    // pane-pins.sh: "recycled pane, explicit sender and leaked markers".
    #[test]
    fn pane_pins_recycled_pane_explicit_sender_and_leaked_markers() -> io::Result<()> {
        let Some(server) = server("pins")? else {
            return Ok(());
        };
        let env = pinned(&server, "a000000000099");
        named(&server, "%0", "original");
        let mut p = panes(&server, env);
        assert!(p.trusted_pane());
        assert_eq!(p.self_pane(""), Ok("%0".into()));
        tmux(
            &server,
            &["set-option", "-p", "-t", "%0", "@agent_id", "a123456789abc"],
        );
        assert!(died(p.self_pane("")).contains("pass --from ME"));
        assert_eq!(p.self_pane("locator"), Ok("%0".into()));
        named(&server, "%0", "replacement");
        p.env.from_pane = "replacement".into();
        assert_eq!(p.self_pane(""), Ok("%0".into()));
        p.env.from_pane.clear();
        p.env.agents_id.clear();
        for marker in ["pinned", "claudecode", "codex"] {
            let mut env = p.env.clone();
            match marker {
                "pinned" => env.pinned = "1".into(),
                "claudecode" => env.claudecode = "1".into(),
                _ => env.codex_thread_id = "unwrapped".into(),
            }
            let q = panes(&server, env);
            let mut q = q;
            assert!(died(q.self_pane("")).contains("tmux-agents start claude"));
        }
        assert_eq!(p.self_pane(""), Ok("%0".into()));
        Ok(())
    }

    // pane-pins.sh / names.sh: unknown --from errors and auto naming.
    #[test]
    fn names_unknown_from_and_auto_name() -> io::Result<()> {
        let Some(server) = server("auto")? else {
            return Ok(());
        };
        let mut env = pinned(&server, "a000000000042");
        env.from_pane = "ghost".into();
        env.home = "/home/none".into();
        let mut p = panes(&server, env);
        let pane = p.self_pane("").unwrap();
        assert_eq!(pane, "%0");
        assert_eq!(p.pane_name("%0"), "claude-tmp-1");
        assert_eq!(p.pane_agent_id("%0"), "a000000000042");
        assert_eq!(
            died(p.self_pane("")),
            "no agent named 'ghost'; you are claude-tmp-1 (pass --from claude-tmp-1)"
        );
        p.env.agents_id = "a000000000077".into();
        assert_eq!(died(p.self_pane("")), "no agent named 'ghost'");
        p.env = Env::default();
        assert_eq!(
            died(p.self_pane("")),
            "not inside a tmux pane (pass --from <your name>)"
        );
        p.env.tmux_pane = "%9".into();
        assert_eq!(died(p.self_pane("")), "pane %9 no longer exists");
        assert_eq!(p.auto_name("%1", true), Ok("claude-tmp-2".into()));
        Ok(())
    }

    // connect-list.sh: shells are excluded from agent use.
    #[test]
    fn connect_list_shell_filtering_refuses_shell_panes() -> io::Result<()> {
        let Some(server) = server("shell")? else {
            return Ok(());
        };
        let p = panes(&server, Env::default());
        named(&server, "%1", "excluded-shell");
        tmux(&server, &["set-option", "-p", "-t", "%1", "@shell", "1"]);
        assert_eq!(
            p.require_agent_pane("%1"),
            Err(Error::Die("excluded-shell is a shell, not an agent".into()))
        );
        assert_eq!(p.require_agent_pane("%0"), Ok(()));
        Ok(())
    }

    #[test]
    fn find_pane_compares_like_awk() {
        assert!(awk_eq("1", "1.0"));
        assert!(awk_eq("01", "1"));
        assert!(awk_eq("", ""));
        assert!(!awk_eq("1a", "1"));
        assert!(!awk_eq("inf", "inf.0"));
        assert!(awk_eq("1e2", "100"));
        assert!(!awk_eq(".", "0"));
    }
}
