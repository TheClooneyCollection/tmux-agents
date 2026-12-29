//! Agent cleanup and ownership walks from `bin/lib.sh`: `clear_agent`,
//! `verify_resume_shell`, the resume hints, `record_closed`,
//! `pane_is_descendant`, `pane_subtree`, `pane_finished`,
//! `agent_identity_lock`, `rename_agent`, `agent_sweep_closed` and the
//! tmux side of the shell command records.
//!
//! Every bash caller runs under `set -e`, so a failed step that bash would
//! exit on returns [`Error::Fail`]. Work accounting, registry sync, record
//! writes, identity allocation and notices belong to other units and come
//! in through [`Hooks`].

use crate::panes::{die, Error, Host, Panes, Result};
use std::{collections::HashSet, fs, io};
use ta_core::{ids::valid_agent_id, names::valid_name};
use ta_store::{lock, paths, shellcmd};

mod sweep;
pub use sweep::sweep_closed;

/// `bash -c ... rename`: dies inside the rename lock print `rename: ...`.
pub const RENAME_PROGRAM: &str = "rename";

/// Pane options `clear_agent` unsets, in the bash order.
pub const CLEARED: &str =
    "agent agent_id codex_wrapper_id tracked launch_hooks parent orphan_of member \
    role mission peers peer_names closed state state_since worked last_turn turns \
    turn_start turn_work turn_active started perm_since codex_startup_wait \
    msg_waiting_since work_closed work_restored activity attention_since \
    explicit_needs_you asking codex_thread resume_shell notes_idle_since \
    notes_digest_at notes_digest_sent_at turn_began last_delivered last_requester";

type ShellResult = std::result::Result<(), shellcmd::Error>;

/// What the lifecycle helpers need beyond pane lookup.
pub trait Hooks: Host {
    /// `sessions_dir`.
    fn sessions_dir(&self) -> std::path::PathBuf;
    /// `agent_save_work PANE`.
    fn save_work(&mut self, pane: &str) -> Result<()>;
    /// `registry sync`.
    fn registry_sync(&mut self) -> Result<()>;
    /// `_migrate_agent_ids_locked`.
    fn migrate_ids_locked(&mut self) -> Result<()>;
    /// `_ensure_agent_id_locked PANE`: the pane's agent ID.
    fn ensure_id_locked(&mut self, pane: &str) -> Result<String>;
    /// `record_set ID KEY VALUE`.
    fn record_set(&mut self, aid: &str, key: &str, value: &str) -> Result<()>;
    /// `tmux-ask --system-notice PANE TEXT`.
    fn notice(&mut self, pane: &str, text: &str) -> Result<()>;
    /// `codex_home_for KIND` succeeds.
    fn codex_home(&mut self, kind: &str) -> bool;
}

/// `${path##*/}` then `${name#-}`.
fn shell_base(path: &str) -> &str {
    let base = path.rsplit('/').next().unwrap_or("");
    base.strip_prefix('-').unwrap_or(base)
}

impl<H: Hooks> Panes<'_, H> {
    /// `x="$(tmux ...)"` under `set -e`: a failed query fails the caller.
    fn must(&self, args: &[&str], quiet: bool) -> Result<String> {
        match self.run(args, quiet) {
            (true, out) => Ok(out),
            _ => Err(Error::Fail),
        }
    }

    fn option(&self, pane: &str, option: &str) -> Result<String> {
        self.must(&["show-options", "-pqv", "-t", pane, option], false)
    }

    /// `tmux display-message -p -t PANE FORMAT`.
    fn show(&self, pane: &str, format: &str, quiet: bool) -> Result<String> {
        self.must(&["display-message", "-p", "-t", pane, format], quiet)
    }

    /// `remove_word PANE OPTION WORD`.
    fn remove_word(&self, pane: &str, option: &str, word: &str) -> Result<()> {
        let cur = self.must(&["show-options", "-pqv", "-t", pane, option], true)?;
        let rest: Vec<&str> = cur.split_whitespace().filter(|w| *w != word).collect();
        if rest.is_empty() {
            self.run(&["set-option", "-pu", "-t", pane, option], true);
            return Ok(());
        }
        self.must(
            &["set-option", "-p", "-t", pane, option, &rest.join(" ")],
            false,
        )
        .map(drop)
    }

    /// `record_closed`: save the work of a sub agent that has a record.
    pub fn record_closed(&mut self, pane: &str) -> Result<()> {
        let name = self.pane_agent_id(pane);
        if name.is_empty() || !self.host.sessions_dir().join(&name).is_file() {
            return Ok(());
        }
        self.host.save_work(pane)
    }

    /// `clear_agent PANE [KEEP]`: shared by takeover and exit; only
    /// takeover (`keep_connections`) retains `@agent` and the peer links.
    pub fn clear_agent(&mut self, pane: &str, keep_connections: bool) -> Result<()> {
        let name = self.pane_name(pane);
        self.record_closed(pane)?;
        self.note_closed(pane, "");
        let others = self.query(&["list-panes", "-a", "-F", "#{pane_id}"], false);
        for other in others.split_whitespace() {
            if !keep_connections {
                self.remove_word(other, "@peers", pane)?;
            }
            if self.query(&["show-options", "-pqv", "-t", other, "@parent"], false) == pane {
                if !name.is_empty() {
                    self.must(
                        &["set-option", "-p", "-t", other, "@orphan_of", &name],
                        false,
                    )?;
                }
                self.must(&["set-option", "-pu", "-t", other, "@parent"], false)?;
            }
        }
        for key in CLEARED.split_whitespace() {
            if keep_connections && matches!(key, "agent" | "peers" | "peer_names") {
                continue;
            }
            self.run(&["set-option", "-pu", "-t", pane, &format!("@{key}")], true);
        }
        self.host.registry_sync()?;
        self.refresh_labels(true)
    }

    /// `verify_resume_shell`: only a live interactive shell with no agent
    /// identity can host an in-place resume.
    pub fn verify_resume_shell(&mut self, pane: &str) -> Result<()> {
        if !self.pane_alive(pane) {
            return die(format!("pane '{pane}' is not live"));
        }
        let agent_id = self.pane_agent_id(pane);
        let tracked = self.option(pane, "@tracked")?;
        let state = self.option(pane, "@state")?;
        let marker = self.option(pane, "@resume_shell")?;
        let shell_name = self.option(pane, "@shell")?;
        let agent = self.pane_name(pane);
        if !(agent_id.is_empty() && tracked != "1" && state.is_empty()) {
            return die(format!(
                "pane '{pane}' still has agent state; --here requires a plain shell"
            ));
        }
        if shell_name != "1" && marker != "1" && !agent.is_empty() {
            return die(format!(
                "pane '{pane}' is not a plain shell; --here requires an interactive shell"
            ));
        }
        let shell = self.show(pane, "#{default-shell}", false)?;
        let current = self.show(pane, "#{pane_current_command}", true)?;
        let (expected, current) = (shell_base(&shell), shell_base(&current));
        if !expected.is_empty() && current == expected {
            return Ok(());
        }
        let family = ["sh", "bash", "dash"];
        if expected != current && family.contains(&expected) && family.contains(&current) {
            return Ok(());
        }
        die(format!("pane '{pane}' is running '{current}', not its interactive shell; --here requires a plain shell"))
    }

    /// `print_top_level_resume_hint KIND NAME [SID] [ROLE]`, with its newline.
    pub fn top_level_resume_hint(
        &mut self,
        kind: &str,
        name: &str,
        sid: &str,
        role: &str,
    ) -> Option<String> {
        let full = matches!(kind, "claude" | "codex") || self.host.codex_home(kind);
        if !full || !valid_name(name) {
            return None;
        }
        let safe = |c: char| c.is_ascii_alphanumeric() || "._:-".contains(c);
        let sid = if sid.chars().all(safe) { sid } else { "" };
        let roles = "main designer interface worker reviewer runner researcher";
        let role_arg = match roles.split(' ').any(|r| r == role) {
            true => format!(" --role {role}"),
            false => String::new(),
        };
        let verb = ["resume", "--resume"][usize::from(kind == "claude")];
        let mut hint = format!("Resume this session with: tmux-agents start {kind} --name {name} --exact{role_arg} -- {verb}");
        if !sid.is_empty() {
            hint = format!("{hint} {sid}");
        }
        Some(hint + "\n")
    }

    /// `pane_is_descendant CHILD ANCESTOR [ORPHAN_OWNER]`: follow exact
    /// pane IDs to a live owner; only dismiss passes `orphan_owner`.
    pub fn pane_is_descendant(&self, child: &str, ancestor: &str, orphan_owner: &str) -> bool {
        if child == ancestor || !(self.pane_alive(ancestor) && self.pane_alive(child)) {
            return false;
        }
        let (mut cursor, mut seen, mut found) = (child.to_owned(), HashSet::new(), false);
        while !cursor.is_empty() {
            let digits = cursor.strip_prefix('%').unwrap_or("");
            if digits.is_empty()
                || !digits.bytes().all(|b| b.is_ascii_digit())
                || seen.contains(&cursor)
            {
                return false;
            }
            if !self.pane_alive(&cursor) {
                return found;
            }
            seen.insert(cursor.clone());
            found |= cursor == ancestor;
            let Ok(parent) = self.option(&cursor, "@parent") else {
                return false;
            };
            if parent.is_empty()
                && !orphan_owner.is_empty()
                && self.query(
                    &["show-options", "-pqv", "-t", &cursor, "@orphan_of"],
                    false,
                ) == orphan_owner
            {
                // A same-named instance nested below this root cannot close its ancestor.
                if self.pane_is_descendant(ancestor, child, "") {
                    return false;
                }
                found = true;
            }
            cursor = parent;
        }
        found
    }

    /// `pane_subtree ROOT`: the root's live subtree, deepest first.
    pub fn pane_subtree(&self, root: &str) -> Option<Vec<String>> {
        if !self.pane_alive(root) {
            return None;
        }
        let parents: std::collections::HashMap<String, String> = self
            .pairs("@parent")
            .into_iter()
            .map(|(p, parent, _)| (p, parent))
            .collect();
        let mut rows: Vec<(usize, &str)> = Vec::new();
        for pane in parents.keys() {
            let (mut cursor, mut seen) = (pane.as_str(), HashSet::new());
            while parents.contains_key(cursor) && seen.insert(cursor) {
                if cursor == root {
                    rows.push((seen.len() - 1, pane));
                    break;
                }
                cursor = &parents[cursor];
            }
        }
        rows.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
        Some(rows.into_iter().map(|(_, pane)| pane.to_owned()).collect())
    }

    /// `pane_finished`: a live pane whose agent is done, or a dead pane.
    pub fn pane_finished(&self, pane: &str) -> bool {
        let fmt = "#{?pane_dead,exited,#{@state}}";
        let state = || self.show(pane, fmt, false).unwrap_or_default();
        self.pane_alive(pane) && matches!(state().as_str(), "done" | "exited")
    }

    /// `_rename_agent_locked`: called under the identity lock; returns the
    /// old name. Its dies print with [`RENAME_PROGRAM`].
    pub fn rename_locked(&mut self, pane: &str, new: &str) -> Result<String> {
        if !valid_name(new) {
            return die(format!(
                "invalid name '{new}' (use letters, digits, . _ ~ and -)"
            ));
        }
        if !self.pane_alive(pane) {
            return die(format!("pane {pane} no longer exists"));
        }
        let old = self.pane_name(pane);
        if old == new {
            return Ok(old);
        }
        let owner = self.find_pane(new);
        if !owner.is_empty() {
            return die(format!("name '{new}' is already used by pane {owner}"));
        }
        // Refusals must not migrate legacy records or allocate an identity.
        self.host.migrate_ids_locked()?;
        let aid = self.host.ensure_id_locked(pane)?;
        if self.host.sessions_dir().join(&aid).is_file() {
            self.host.record_set(&aid, "name", new)?;
        }
        self.host.set(pane, "@agent", Some(new))?;
        self.refresh_labels(false)?;
        Ok(old)
    }

    /// `rename_agent PANE NEW`: rename under the exclusive identity lock,
    /// then tell the pane and each live peer.
    pub fn rename_agent(&mut self, pane: &str, new: &str) -> Result<()> {
        let old = match identity_locked(lock::Mode::Exclusive, || self.rename_locked(pane, new)) {
            Ok(result) => result?,
            Err(e) => {
                eprintln!("{e}");
                return Err(Error::Fail);
            }
        };
        if old == new {
            return Ok(());
        }
        let told = format!("you are now {new}; pass --from {new} from now on");
        self.host.notice(pane, &told)?;
        let shown = if old.is_empty() { pane } else { &old };
        for peer in self.get_peers(pane) {
            self.host.notice(&peer, &format!("{shown} is now {new}"))?;
        }
        Ok(())
    }

    /// `clear_shell_command ID` against this server.
    pub fn clear_shell_command(&self, id: &str) -> ShellResult {
        let dir = shellcmd::commands_dir(&self.host.sessions_dir());
        shellcmd::clear(&dir, id, &mut ShellPanes(self))
    }

    /// `clear_owned_shell_commands OWNER` against this server.
    pub fn clear_owned_shell_commands(&self, owner: &str) -> ShellResult {
        let dir = shellcmd::commands_dir(&self.host.sessions_dir());
        shellcmd::clear_owned(&dir, owner, &mut ShellPanes(self))
    }

    /// `disown_shell_commands OWNER`.
    pub fn disown_shell_commands(&self, owner: &str) -> io::Result<()> {
        shellcmd::disown(&shellcmd::commands_dir(&self.host.sessions_dir()), owner)
    }
}

const ID: &str = "#{@shell_command_id}";

/// The Perl query and kill in `clear_shell_command`, stderr inherited.
struct ShellPanes<'p, 'a, H: Host>(&'p Panes<'a, H>);

impl<H: Host> shellcmd::Panes for ShellPanes<'_, '_, H> {
    fn command_id(&mut self, pane: &str) -> String {
        let out = self
            .0
            .query(&["display-message", "-p", "-t", pane, ID], false);
        out.lines().next().unwrap_or("").to_owned()
    }
    fn kill(&mut self, pane: &str) {
        self.0.run(&["kill-pane", "-t", pane], false);
    }
}

/// `print_sub_agent_resume_hint ID`, with its newline.
pub fn sub_agent_resume_hint(id: &str) -> Option<String> {
    valid_agent_id(id)
        .then(|| format!("Resume this sub agent with: tmux-spawn --resume-id {id} --here\n"))
}

/// `agent_identity_lock MODE CMD`: run `f` holding the queue identity lock,
/// which serializes identity changes against publication and delivery.
pub fn identity_locked<T>(mode: lock::Mode, f: impl FnOnce() -> T) -> io::Result<T> {
    let path = paths::identity_lock();
    if let Some(root) = path.parent() {
        if let Err(e) = fs::create_dir_all(root) {
            eprintln!("mkdir: {}: {e}", root.display());
        }
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    lock::identity_lock_fd(&file, &path, mode)?;
    Ok(f())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panes::tests::{panes, server, tmux, Fake, Server};
    use crate::panes::Env;
    use std::{cell::RefCell, path::PathBuf, rc::Rc};

    type Log = Rc<RefCell<Vec<String>>>;

    struct Hooked {
        fake: Fake,
        dir: PathBuf,
        log: Log,
    }

    impl Host for Hooked {
        fn set(&mut self, pane: &str, option: &str, value: Option<&str>) -> Result<()> {
            self.fake.set(pane, option, value)
        }
        fn get(&mut self, pane: &str, option: &str) -> String {
            self.fake.get(pane, option)
        }
        fn ensure_id(&mut self, pane: &str) -> Result<()> {
            self.fake.ensure_id(pane)
        }
        fn name_kind(&mut self, pane: &str) -> String {
            self.fake.name_kind(pane)
        }
        fn name_by_id(&mut self, aid: &str) -> String {
            self.fake.name_by_id(aid)
        }
        fn pause(&mut self) {}
    }

    impl Hooks for Hooked {
        fn sessions_dir(&self) -> PathBuf {
            self.dir.clone()
        }
        fn save_work(&mut self, pane: &str) -> Result<()> {
            // The counters must be read while the identity still exists.
            let id = self.fake.get(pane, "@agent_id");
            self.log.borrow_mut().push(format!("save {pane} {id}"));
            Ok(())
        }
        fn registry_sync(&mut self) -> Result<()> {
            self.log.borrow_mut().push("sync".into());
            Ok(())
        }
        fn migrate_ids_locked(&mut self) -> Result<()> {
            self.log.borrow_mut().push("migrate".into());
            Ok(())
        }
        fn ensure_id_locked(&mut self, pane: &str) -> Result<String> {
            self.fake.ensure_id(pane)?;
            Ok(self.fake.get(pane, "@agent_id"))
        }
        fn record_set(&mut self, aid: &str, key: &str, value: &str) -> Result<()> {
            self.log
                .borrow_mut()
                .push(format!("record {aid} {key}={value}"));
            Ok(())
        }
        fn notice(&mut self, pane: &str, text: &str) -> Result<()> {
            self.log.borrow_mut().push(format!("notice {pane} {text}"));
            Ok(())
        }
        fn codex_home(&mut self, kind: &str) -> bool {
            kind == "codex-2nd"
        }
    }

    fn scratch(tag: &str) -> PathBuf {
        let name = format!("ta-lifecycle-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn hooked<'a>(server: &'a Server, tag: &str) -> (Panes<'a, Hooked>, Log) {
        let p = panes(server, Env::default());
        let log = Log::default();
        let host = Hooked {
            fake: p.host,
            dir: scratch(tag),
            log: log.clone(),
        };
        (Panes::new(p.tmux, host, p.env), log)
    }

    fn opt(server: &Server, pane: &str, option: &str) -> String {
        tmux(server, &["show-options", "-pqv", "-t", pane, option])
    }

    fn set(server: &Server, pane: &str, option: &str, value: &str) {
        tmux(server, &["set-option", "-p", "-t", pane, option, value]);
    }

    /// A new `cat` pane, returning its ID.
    fn pane(server: &Server) -> String {
        let args = ["new-window", "-d", "-P", "-F", "#{pane_id}", "exec cat"];
        tmux(server, &args)
    }

    // sub-exit.sh: "work saved before clearing", "exit clears identity",
    // "reverse peers disconnected", "direct child becomes unowned" and
    // "parent learns closed identity".
    #[test]
    fn sub_exit_clear_agent_saves_then_clears() -> io::Result<()> {
        let Some(server) = server("clear")? else {
            return Ok(());
        };
        let (mut p, log) = hooked(&server, "clear");
        let owned = pane(&server);
        set(&server, "%1", "@agent", "child");
        set(&server, "%1", "@agent_id", "a000000000001");
        set(&server, "%1", "@peers", "%0");
        set(&server, "%1", "@state", "working");
        set(&server, "%0", "@agent", "main");
        set(&server, "%0", "@peers", "%1 %9");
        // %9 is dead: refresh_labels prunes it, as bash does.
        set(&server, &owned, "@parent", "%1");
        fs::write(p.host.dir.join("a000000000001"), "pane=%1\n")?;
        p.clear_agent("%1", false).unwrap();
        assert_eq!(log.borrow()[..2], ["save %1 a000000000001", "sync"]);
        for key in ["@agent", "@agent_id", "@peers", "@state"] {
            assert_eq!(opt(&server, "%1", key), "", "{key}");
        }
        assert_eq!(opt(&server, "%0", "@peers"), "");
        assert_eq!(opt(&server, "%0", "@closed"), "a000000000001");
        assert_eq!(opt(&server, &owned, "@parent"), "");
        assert_eq!(opt(&server, &owned, "@orphan_of"), "child");
        Ok(())
    }

    // rename.sh takeover: a replacement keeps its name and connections.
    #[test]
    fn rename_takeover_keeps_connections() -> io::Result<()> {
        let Some(server) = server("keep")? else {
            return Ok(());
        };
        let (mut p, log) = hooked(&server, "keep");
        set(&server, "%1", "@agent", "child");
        set(&server, "%1", "@peers", "%0");
        set(&server, "%1", "@role", "worker");
        set(&server, "%0", "@peers", "%1");
        p.clear_agent("%1", true).unwrap();
        assert_eq!(opt(&server, "%1", "@agent"), "child");
        assert_eq!(opt(&server, "%1", "@peers"), "%0");
        assert_eq!(opt(&server, "%1", "@role"), "");
        assert_eq!(opt(&server, "%0", "@peers"), "%1");
        // No record, so nothing is saved.
        assert_eq!(*log.borrow(), ["sync"]);
        Ok(())
    }

    // dismiss.sh: "self dismissal refused", "ancestor dismissal refused",
    // "stale parent refused", "direct owner survives missing higher
    // ancestor" and "orphan name does not authorize closing an ancestor".
    #[test]
    fn dismiss_descendant_rules() -> io::Result<()> {
        let Some(server) = server("desc")? else {
            return Ok(());
        };
        let (p, _) = hooked(&server, "desc");
        let child = pane(&server);
        set(&server, "%1", "@parent", "%0");
        set(&server, &child, "@parent", "%1");
        assert!(!p.pane_is_descendant("%0", "%0", ""));
        assert!(p.pane_is_descendant(&child, "%0", ""));
        assert!(!p.pane_is_descendant("%1", &child, ""));
        set(&server, "%1", "@parent", "%999999");
        assert!(!p.pane_is_descendant(&child, "%0", ""));
        assert!(p.pane_is_descendant(&child, "%1", ""));
        set(&server, "%1", "@parent", "bogus");
        assert!(!p.pane_is_descendant(&child, "%1", ""));
        // A cycle reachable from the child rejects ownership.
        set(&server, "%1", "@parent", &child);
        assert!(!p.pane_is_descendant(&child, "%1", ""));
        tmux(&server, &["set-option", "-pu", "-t", "%1", "@parent"]);
        set(&server, "%1", "@orphan_of", "child");
        assert!(!p.pane_is_descendant("%1", &child, "child"));
        Ok(())
    }

    // dismiss.sh: "unrelated caller cannot close orphan" and "relaunched
    // parent can close orphan descendant".
    #[test]
    fn dismiss_orphan_owner_by_name() -> io::Result<()> {
        let Some(server) = server("orphan")? else {
            return Ok(());
        };
        let (p, _) = hooked(&server, "orphan");
        let child = pane(&server);
        set(&server, "%1", "@orphan_of", "orphan-parent");
        set(&server, &child, "@parent", "%1");
        assert!(!p.pane_is_descendant("%1", "%0", ""));
        assert!(!p.pane_is_descendant(&child, "%0", "main"));
        assert!(p.pane_is_descendant(&child, "%0", "orphan-parent"));
        assert!(p.pane_is_descendant("%1", "%0", "orphan-parent"));
        Ok(())
    }

    // dismiss.sh: subtree closes deepest first; --done-only needs finished.
    #[test]
    fn dismiss_subtree_deepest_first_and_finished() -> io::Result<()> {
        let Some(server) = server("tree")? else {
            return Ok(());
        };
        let (p, _) = hooked(&server, "tree");
        let (a, b) = (pane(&server), pane(&server));
        set(&server, "%1", "@parent", "%0");
        set(&server, &a, "@parent", "%1");
        set(&server, &b, "@parent", &a);
        let tree = p.pane_subtree("%1").unwrap();
        assert_eq!(tree, [b.clone(), a.clone(), "%1".to_owned()]);
        assert_eq!(p.pane_subtree(&b).unwrap(), std::slice::from_ref(&b));
        assert!(p.pane_subtree("%999999").is_none());
        // A cycle outside the subtree cannot loop.
        set(&server, "%0", "@parent", &b);
        assert_eq!(p.pane_subtree("%1").unwrap().len(), 4);
        assert!(!p.pane_finished("%1"));
        set(&server, "%1", "@state", "done");
        assert!(p.pane_finished("%1"));
        assert!(!p.pane_finished("%999999"));
        Ok(())
    }

    // rename.sh: invalid and taken names are refused before any identity
    // work; a rename updates the record and tells the pane and its peers.
    #[test]
    fn rename_refusals_and_notices() -> io::Result<()> {
        let Some(server) = server("rename")? else {
            return Ok(());
        };
        let (mut p, log) = hooked(&server, "rename");
        set(&server, "%0", "@agent", "parent");
        set(&server, "%1", "@agent", "child");
        set(&server, "%1", "@peers", "%0");
        let bad = p.rename_locked("%1", "bad name").unwrap_err();
        let want = "invalid name 'bad name' (use letters, digits, . _ ~ and -)";
        assert_eq!(bad, Error::Die(want.into()));
        let taken = p.rename_locked("%1", "parent").unwrap_err();
        assert_eq!(
            taken,
            Error::Die("name 'parent' is already used by pane %0".into())
        );
        let gone = p.rename_locked("%999999", "x").unwrap_err();
        assert_eq!(gone, Error::Die("pane %999999 no longer exists".into()));
        assert!(log.borrow().is_empty());
        assert_eq!(p.rename_locked("%1", "child").unwrap(), "child");
        p.host.ensure_id_locked("%1").unwrap();
        let aid = opt(&server, "%1", "@agent_id");
        fs::write(p.host.dir.join(&aid), "name=child\n")?;
        assert_eq!(p.rename_locked("%1", "kid").unwrap(), "child");
        assert_eq!(opt(&server, "%1", "@agent"), "kid");
        assert_eq!(opt(&server, "%0", "@peer_names"), "");
        assert_eq!(
            *log.borrow(),
            ["migrate".to_owned(), format!("record {aid} name=kid")]
        );
        Ok(())
    }

    // rename.sh: the pane and each peer get a durable notice.
    #[test]
    fn rename_agent_notifies_pane_and_peers() -> io::Result<()> {
        let Some(server) = server("notice")? else {
            return Ok(());
        };
        let (mut p, log) = hooked(&server, "notice");
        set(&server, "%1", "@agent", "child");
        set(&server, "%1", "@peers", "%0");
        p.rename_agent("%1", "kid").unwrap();
        let log = log.borrow();
        assert_eq!(
            log[log.len() - 2],
            "notice %1 you are now kid; pass --from kid from now on"
        );
        assert_eq!(log[log.len() - 1], "notice %0 child is now kid");
        Ok(())
    }

    // sub-exit.sh: "sub agent prints a resumable identity hint", and the
    // top-level hint start prints on exit.
    #[test]
    fn sub_exit_resume_hints() -> io::Result<()> {
        let Some(server) = server("hint")? else {
            return Ok(());
        };
        let (mut p, _) = hooked(&server, "hint");
        let hint = p.top_level_resume_hint("claude", "main", "abc-1", "worker");
        let want = "Resume this session with: tmux-agents start claude --name main --exact --role worker -- --resume abc-1\n";
        assert_eq!(hint.as_deref(), Some(want));
        let hint = p.top_level_resume_hint("codex-2nd", "m", "x;rm", "boss");
        let want =
            "Resume this session with: tmux-agents start codex-2nd --name m --exact -- resume\n";
        assert_eq!(hint.as_deref(), Some(want));
        assert!(p.top_level_resume_hint("bash", "m", "", "").is_none());
        assert!(p
            .top_level_resume_hint("codex", "bad name", "", "")
            .is_none());
        let sub = sub_agent_resume_hint("a000000000001").unwrap();
        assert_eq!(
            sub,
            "Resume this sub agent with: tmux-spawn --resume-id a000000000001 --here\n"
        );
        assert!(sub_agent_resume_hint("").is_none());
        Ok(())
    }

    // shell-panes.sh / sub-exit.sh: --here needs a plain interactive shell.
    #[test]
    fn shell_panes_resume_here_requires_plain_shell() -> io::Result<()> {
        let Some(server) = server("here")? else {
            return Ok(());
        };
        let (mut p, _) = hooked(&server, "here");
        let die = |m: &str| Err(Error::Die(m.into()));
        let live = "pane '%999999' is not live";
        assert_eq!(p.verify_resume_shell("%999999"), die(live));
        set(&server, "%1", "@tracked", "1");
        let state = "pane '%1' still has agent state; --here requires a plain shell";
        assert_eq!(p.verify_resume_shell("%1"), die(state));
        set(&server, "%1", "@tracked", "0");
        set(&server, "%1", "@agent", "worker");
        let plain = "pane '%1' is not a plain shell; --here requires an interactive shell";
        assert_eq!(p.verify_resume_shell("%1"), die(plain));
        set(&server, "%1", "@shell", "1");
        let cat =
            "pane '%1' is running 'cat', not its interactive shell; --here requires a plain shell";
        assert_eq!(p.verify_resume_shell("%1"), die(cat));
        assert_eq!(shell_base("/bin/-bash"), "bash");
        Ok(())
    }

    // command-panes.sh: "finished command records are removed when their
    // stable owner is dismissed", through the live pane check.
    #[test]
    fn command_panes_owner_dismissal_kills_live_command() -> io::Result<()> {
        let Some(server) = server("cmd")? else {
            return Ok(());
        };
        let (p, _) = hooked(&server, "cmd");
        let dir = shellcmd::commands_dir(&p.host.dir);
        fs::create_dir_all(&dir)?;
        let run = pane(&server);
        set(&server, &run, "@shell_command_id", "c00000000000a");
        let record = format!("pane={run}\nparent=a000000000001\n");
        fs::write(dir.join("c00000000000a.record"), record)?;
        p.disown_shell_commands("a000000000009")?;
        p.clear_owned_shell_commands("a000000000001").unwrap();
        assert!(!p.pane_alive(&run));
        assert!(!dir.join("c00000000000a.record").exists());
        assert!(matches!(
            p.clear_shell_command("x"),
            Err(shellcmd::Error::InvalidId)
        ));
        Ok(())
    }
}
