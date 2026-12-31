//! Agent identity and the one-time migrations from `bin/lib.sh`:
//! `pane_agent_id`, `find_pane_by_id`, `ensure_agent_id`,
//! `agent_name_by_id`, `record_get`, `record_ids_by_name`,
//! `ensure_agent_ids` with `_migrate_agent_ids_locked`, and
//! `migrate_turn_state`.
//!
//! This crate never runs tmux itself, so every tmux command goes through
//! [`Tmux`] with the argv bash uses. Migrations run only when a writer calls
//! them, never from loading this module or from list or chip rendering. The
//! `.ids-v1` marker and the `@tmux_agents_state_version` option guard them.
//!
//! `Ok(None)` is a silent `return 1`. `Err` is a failure with a message,
//! where bash's Perl would `die` (exit 255) or a lock would time out.

use crate::lock;
use std::cell::RefCell;
use std::ffi::OsStr;
use std::fmt::Display;
use std::fs::{self, File};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use ta_core::ids::{self, valid_agent_id};
use ta_core::migrate::Bytes;

/// The tmux client these helpers drive.
pub trait Tmux {
    /// Run one tmux command and return its status and stdout. `quiet` is
    /// `2>/dev/null`; otherwise tmux's stderr reaches ours.
    fn run(&mut self, args: &[&[u8]], quiet: bool) -> io::Result<(bool, Bytes)>;
}

/// One tmux command: the space-separated `words`, then `tail` verbatim.
fn raw(t: &mut impl Tmux, words: &str, tail: &[&[u8]], quiet: bool) -> (bool, Bytes) {
    let mut args: Vec<&[u8]> = words.split(' ').map(str::as_bytes).collect();
    args.extend_from_slice(tail);
    t.run(&args, quiet).unwrap_or_default()
}

/// `$(tmux ...)`: status and stdout without trailing newlines.
fn query(t: &mut impl Tmux, words: &str, tail: &[&[u8]], quiet: bool) -> (bool, Bytes) {
    let (ok, mut out) = raw(t, words, tail, quiet);
    out.truncate(out.len() - out.iter().rev().take_while(|&&b| b == b'\n').count());
    (ok, out)
}

fn set(t: &mut impl Tmux, pane: &[u8], key: &[u8], value: &[u8]) -> bool {
    raw(t, "set-option -p -t", &[pane, key, value], false).0
}

fn ctx<T>(result: io::Result<T>, what: impl Display) -> io::Result<T> {
    result.map_err(|e| io::Error::other(format!("{what}: {e}")))
}

fn file(dir: &Path, name: &[u8]) -> PathBuf {
    dir.join(OsStr::from_bytes(name))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `record_get ID KEY`: the last value of `KEY`, empty when the record or
/// key is missing, `None` for an invalid ID. As in the awk, a line with no
/// `=` that equals `KEY` is its own value.
pub fn record_get(dir: &Path, id: &str, key: &[u8]) -> Option<Bytes> {
    if !valid_agent_id(id) {
        return None;
    }
    let raw = fs::read(dir.join(id)).unwrap_or_default();
    if let Some(fields) = ta_core::kv::json_fields(&raw) {
        let found = fields.into_iter().find(|(k, _)| k == key);
        return Some(found.map(|(_, v)| v).unwrap_or_default());
    }
    let mut value = Bytes::new();
    for line in ta_core::kv::lines_of(&raw) {
        let i = line.iter().position(|&b| b == b'=');
        if line[..i.unwrap_or(line.len())] == *key {
            value = line[i.map_or(0, |i| i + 1)..].to_vec();
        }
    }
    Some(value)
}

/// `record_ids_by_name NAME`: IDs of every record labelled `NAME`.
pub fn record_ids_by_name(dir: &Path, name: &[u8]) -> Vec<String> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut ids: Vec<String> = entries
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    ids.retain(|id| valid_agent_id(id) && dir.join(id).is_file());
    ids.sort();
    ids.retain(|id| record_get(dir, id, b"name").as_deref() == Some(name));
    ids
}

/// `pane_name`: the pane's `@agent`.
pub fn pane_name(t: &mut impl Tmux, pane: &[u8]) -> Bytes {
    query(t, "display-message -p -t", &[pane, b"#{@agent}"], true).1
}

/// `pane_agent_id`: status and the pane's `@agent_id`.
pub fn pane_agent_id(t: &mut impl Tmux, pane: &[u8]) -> (bool, Bytes) {
    query(t, "display-message -p -t", &[pane, b"#{@agent_id}"], true)
}

/// `find_pane_by_id`: the first pane holding `id`, empty when none or when
/// `id` is invalid.
pub fn find_pane_by_id(t: &mut impl Tmux, id: &str) -> Bytes {
    if !valid_agent_id(id) {
        return Bytes::new();
    }
    let out = raw(t, "list-panes -a -F", &[b"#{pane_id} #{@agent_id}"], false).1;
    for line in ta_core::kv::lines_of(&out) {
        let mut words = line
            .split(u8::is_ascii_whitespace)
            .filter(|w| !w.is_empty());
        if let (Some(pane), Some(aid)) = (words.next(), words.next()) {
            if aid == id.as_bytes() {
                return pane.to_vec();
            }
        }
    }
    Bytes::new()
}

/// `agent_name_by_id`: the live label, else the record's `name`.
pub fn agent_name_by_id(t: &mut impl Tmux, dir: &Path, id: &str) -> Option<Bytes> {
    match find_pane_by_id(t, id) {
        _ if !valid_agent_id(id) => None,
        pane if pane.is_empty() => record_get(dir, id, b"name"),
        pane => Some(pane_name(t, &pane)),
    }
}

fn is_shell(t: &mut impl Tmux, pane: &[u8]) -> bool {
    query(t, "show-option -pqv -t", &[pane, b"@shell"], false).1 == b"1"
}

fn pane_alive(t: &mut impl Tmux, pane: &[u8]) -> bool {
    let out = query(t, "list-panes -a -F #{pane_id}", &[], false).1;
    out.split(|&b| b == b'\n').any(|line| line == pane)
}

/// `agent_identity_lock`: the queue identity lock, created as needed.
pub fn identity_lock(mode: lock::Mode) -> io::Result<File> {
    #[cfg(test)]
    let path = tests::identity_lock_path();
    #[cfg(not(test))]
    let path = crate::paths::identity_lock();
    identity_lock_at(&path, mode)
}

/// The lock at `path`, left open across exec like bash's `exec 9>>lock`
/// before `exec "$@"`, so children hold it too. A failed `mkdir -p` fails
/// the open, as it does in bash.
pub fn identity_lock_at(path: &Path, mode: lock::Mode) -> io::Result<File> {
    let root = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(root).map_err(|e| named(root, e))?;
    let file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| named(path, e))?;
    lock::identity_lock_fd(&file, path, mode)?;
    lock::keep_across_exec(&file)?;
    Ok(file)
}

fn named(path: &Path, e: io::Error) -> io::Error {
    io::Error::new(e.kind(), format!("{}: {e}", path.display()))
}

/// `ensure_agent_id PANE [ID [wrapper]]`: the pane's stable ID. An explicit
/// ID restores a closed identity; another identity is never overwritten and
/// an ID live elsewhere is never adopted.
pub fn ensure_agent_id(
    t: &mut impl Tmux,
    dir: &Path,
    pane: &[u8],
    requested: &str,
    wrapper: bool,
) -> io::Result<Option<String>> {
    if is_shell(t, pane) {
        return Ok(None);
    }
    let (ok, aid) = pane_agent_id(t, pane);
    let aid = text(&aid);
    if !ok || valid_agent_id(&aid) {
        let same = ok && (requested.is_empty() || aid == requested);
        return Ok(same.then_some(aid));
    }
    let _guard = identity_lock(lock::Mode::Exclusive)?;
    Ok(ensure_agent_id_locked(t, dir, pane, requested, wrapper))
}

pub fn ensure_agent_id_locked(
    t: &mut impl Tmux,
    dir: &Path,
    pane: &[u8],
    requested: &str,
    wrapper: bool,
) -> Option<String> {
    if !pane_alive(t, pane) || is_shell(t, pane) {
        return None;
    }
    let mut aid = text(&pane_agent_id(t, pane).1);
    if !requested.is_empty() {
        let mine = aid.is_empty() || aid == requested;
        if !valid_agent_id(requested) || !mine {
            return None;
        }
        let owner = find_pane_by_id(t, requested);
        (owner.is_empty() || owner == pane).then_some(())?;
        aid = requested.to_owned();
    } else if !valid_agent_id(&aid) {
        aid = new_agent_id(t, dir).ok()?;
        // Only mark IDs allocated here, never ones a wrapper found in use.
        if wrapper && !set(t, pane, b"@codex_wrapper_id", aid.as_bytes()) {
            return None;
        }
    }
    set(t, pane, b"@agent_id", aid.as_bytes()).then_some(aid)
}

/// `new_agent_id`: an ID with no session record and no live pane.
pub fn new_agent_id(t: &mut impl Tmux, dir: &Path) -> io::Result<String> {
    let t = RefCell::new(t);
    let live = |aid: &str| !find_pane_by_id(*t.borrow_mut(), aid).is_empty();
    ids::new_agent_id(|aid| dir.join(aid).exists() || live(aid))
}

mod migration;
pub use migration::{ensure_agent_ids, migrate_agent_ids_locked, migrate_turn_state};

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::BTreeMap;
    use ta_core::migrate;

    type Options = BTreeMap<Bytes, Bytes>;

    /// A tmux server in memory. `fail_sets` mirrors the suite's shim: once
    /// its count reaches zero, every `set-option` fails.
    #[derive(Default)]
    struct Fake {
        panes: Vec<(Bytes, Options)>,
        server: Options,
        fail_sets: Option<usize>,
        forbid: bool,
        calls: Cell<usize>,
    }

    fn s(v: &str) -> Bytes {
        v.as_bytes().to_vec()
    }

    impl Fake {
        fn with(panes: &[(&str, &[(&str, &str)])]) -> Self {
            let pane = |(p, o): &(&str, &[(&str, &str)])| {
                (s(p), o.iter().map(|(k, v)| (s(k), s(v))).collect())
            };
            Fake {
                panes: panes.iter().map(pane).collect(),
                ..Fake::default()
            }
        }
        fn opt(&self, pane: &str, key: &str) -> Bytes {
            let found = self.panes.iter().find(|(p, _)| p == pane.as_bytes());
            found
                .and_then(|(_, o)| o.get(key.as_bytes()).cloned())
                .unwrap_or_default()
        }
        fn format(pane: &(Bytes, Options), fmt: &[u8]) -> Bytes {
            let (mut out, mut rest) = (Bytes::new(), fmt);
            while let Some(i) = rest.windows(2).position(|w| w == b"#{") {
                out.extend_from_slice(&rest[..i]);
                let end = i + rest[i..].iter().position(|&b| b == b'}').unwrap();
                let key = &rest[i + 2..end];
                let value = if key == b"pane_id" {
                    Some(&pane.0)
                } else {
                    pane.1.get(key)
                };
                out.extend_from_slice(value.map_or(&[][..], Vec::as_slice));
                rest = &rest[end + 1..];
            }
            out.extend_from_slice(rest);
            out
        }
        fn pane(&mut self, target: &[u8]) -> Option<&mut (Bytes, Options)> {
            self.panes.iter_mut().find(|(p, _)| p == target)
        }
        fn set(&mut self, args: &[&[u8]]) -> bool {
            if let Some(left) = self.fail_sets.as_mut() {
                if *left == 0 {
                    return false;
                }
                *left -= 1;
            }
            match args {
                [b"-s", key, value] => {
                    self.server.insert(key.to_vec(), value.to_vec());
                    true
                }
                [b"-p", b"-t", pane, key, value] => self
                    .pane(pane)
                    .map(|p| p.1.insert(key.to_vec(), value.to_vec()))
                    .is_some(),
                [b"-pu", b"-t", pane, key] => self.pane(pane).map(|p| p.1.remove(*key)).is_some(),
                _ => panic!("unexpected set-option {args:?}"),
            }
        }
    }

    impl Tmux for Fake {
        fn run(&mut self, args: &[&[u8]], _quiet: bool) -> io::Result<(bool, Bytes)> {
            assert!(!self.forbid, "unexpected tmux call {args:?}");
            self.calls.set(self.calls.get() + 1);
            let line = |v: Option<&Bytes>| [v.map_or(&[][..], Vec::as_slice), b"\n"].concat();
            Ok(match args {
                [b"list-panes", b"-a", b"-F", fmt] => (
                    true,
                    self.panes
                        .iter()
                        .flat_map(|p| [Fake::format(p, fmt), s("\n")].concat())
                        .collect(),
                ),
                [b"display-message", b"-p", b"-t", pane, fmt] => {
                    match self.panes.iter().find(|(p, _)| p == pane) {
                        Some(p) => (true, [Fake::format(p, fmt), s("\n")].concat()),
                        None => (false, Bytes::new()),
                    }
                }
                [b"show-option" | b"show-options", b"-pqv", b"-t", pane, key] => {
                    (true, line(self.pane(pane).and_then(|p| p.1.get(*key))))
                }
                [b"show-options", b"-sqv", key] => (true, line(self.server.get(*key))),
                [b"set-option", rest @ ..] => (self.set(rest), Bytes::new()),
                _ => panic!("unexpected tmux {args:?}"),
            })
        }
    }

    struct Tree(PathBuf);
    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn tree(name: &str) -> Tree {
        let path = std::env::temp_dir().join(format!("ta-identity-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Tree(path)
    }

    // Each test thread owns a queue lock, independent of other CI processes
    // and of the user's live queue. Repeated acquisitions use the same inode.
    pub(super) fn identity_lock_path() -> PathBuf {
        thread_local! {
            static QUEUE: Tree = tree(&format!("queue-{:?}", std::thread::current().id()));
        }
        QUEUE.with(|queue| queue.0.join(".identity.lock"))
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn snapshot_dir(dir: &Path) -> BTreeMap<PathBuf, Bytes> {
        let mut out = BTreeMap::new();
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.extend(snapshot_dir(&path));
            } else {
                out.insert(path.clone(), fs::read(&path).unwrap());
            }
        }
        out
    }

    const SOCK: &str = "agent-ids-test";

    struct Seed {
        _tree: Tree,
        d: PathBuf,
        q: PathBuf,
        originals: BTreeMap<PathBuf, Bytes>,
        flat: BTreeMap<PathBuf, Bytes>,
    }

    const RECORDS: [(&str, &str); 7] = [
        (
            "live",
            "kind=codex\nid=live-conversation\ndir=/tmp/with spaces\nextra=a=b\n",
        ),
        (
            "parent",
            "kind=claude\nid=parent-conversation\nclosed=100\n",
        ),
        (
            "child",
            "kind=codex\nid=child-conversation\nparent=parent\nclosed=101\n",
        ),
        (
            "a111111111111",
            "kind=claude\nid=id-shaped-conversation\nparent=child\nclosed=102\n",
        ),
        (
            "orphan",
            "kind=codex\nid=orphan-conversation\nparent=missing\nclosed=103\n",
        ),
        // A replacement written by an earlier interrupted migration recovers
        // its old name mapping, even when its original filename is gone.
        (
            "a222222222222",
            "agent_id=a222222222222\nname=recovered\nid=recovered-conversation\nclosed=104\n",
        ),
        (
            "recovered-child",
            "id=recovered-child-conversation\nparent=recovered\nclosed=105\n",
        ),
    ];

    const QUEUE: [(&str, &str); 7] = [
        (
            "SOCK/1.meta",
            "from_name=live\nto_name=child\nkind=request\n",
        ),
        ("SOCK/1.msg", "body stays untouched\n"),
        (
            "SOCK/2.meta",
            "from_name=parent\nto_name=child\nkind=reply\n",
        ),
        ("SOCK/2.undelivered", "undelivered body\n"),
        ("3.meta", "from_name=live\nto_name=parent\n"),
        ("4.meta", "from_name=live\nto_name=parent\nserver=foreign\n"),
        ("foreign/5.meta", "from_name=live\nto_name=parent\n"),
    ];

    fn seed(name: &str) -> Seed {
        let tree = tree(name);
        let d = tree.0.join("state/tmux-agents").join(SOCK).join("sessions");
        let q = tree.0.join("queue");
        RECORDS.iter().for_each(|(n, t)| write(&d.join(n), t));
        let originals = snapshot_dir(&d);
        QUEUE
            .iter()
            .for_each(|(n, t)| write(&q.join(n.replace("SOCK", SOCK)), t));
        let mine = q.join(SOCK);
        let flat = snapshot_dir(&q)
            .into_iter()
            .filter(|(p, _)| !p.starts_with(&mine))
            .collect();
        // Directories are never copied, including leftover partial stages.
        write(&d.join("nested/child"), "not a record\n");
        write(&d.join(".pre-ids-v1.interrupted/live"), "partial copy\n");
        Seed {
            _tree: tree,
            d,
            q,
            originals,
            flat,
        }
    }

    fn live_fake() -> Fake {
        Fake::with(&[
            (
                "%0",
                &[
                    ("@agent", "live"),
                    ("@closed", "parent child a111111111111"),
                ],
            ),
            ("%1", &[("@shell", "1"), ("@agent", "sh")]),
        ])
    }

    fn rebased(map: &BTreeMap<PathBuf, Bytes>, from: &Path, to: &Path) -> BTreeMap<PathBuf, Bytes> {
        map.iter()
            .map(|(p, v)| (to.join(p.strip_prefix(from).unwrap()), v.clone()))
            .collect()
    }

    fn originals_intact(seed: &Seed) {
        let current = snapshot_dir(&seed.d);
        assert!(seed
            .originals
            .iter()
            .all(|(p, v)| current.get(p) == Some(v)));
    }

    #[test]
    fn agent_ids_interrupted_backup_or_journal_without_backup_changes_nothing() {
        let seed = seed("interrupt");
        let mut t = live_fake();
        // A file where the backup goes makes publishing fail after the copy.
        write(&seed.d.join(".pre-ids-v1"), "");
        let before = snapshot_dir(&seed.q);
        assert!(ensure_agent_ids(&mut t, &seed.d, Some(&seed.q)).is_err());
        assert!(!seed.d.join(".ids-journal").exists());
        originals_intact(&seed);
        assert!(t.opt("%0", "@agent_id").is_empty());
        assert_eq!(snapshot_dir(&seed.q), before);
        fs::remove_file(seed.d.join(".pre-ids-v1")).unwrap();
        // Never label a possibly partial old migration as an original backup.
        write(&seed.d.join(".ids-journal"), "{}\n");
        let err = ensure_agent_ids(&mut t, &seed.d, Some(&seed.q)).unwrap_err();
        assert!(err
            .to_string()
            .contains("migration journal exists without original backup"));
        assert!(!seed.d.join(".pre-ids-v1").exists());
        originals_intact(&seed);
        assert_eq!(snapshot_dir(&seed.q), before);
    }

    fn ids(seed: &Seed, name: &str) -> String {
        let found = record_ids_by_name(&seed.d, name.as_bytes());
        assert_eq!(found.len(), 1, "{name}");
        found[0].clone()
    }

    fn get(seed: &Seed, id: &str, key: &str) -> String {
        String::from_utf8(record_get(&seed.d, id, key.as_bytes()).unwrap()).unwrap()
    }

    fn crash_twice_then_finish(seed: &Seed, t: &mut Fake) {
        // Death after replacements and before the marker: replay the journal.
        t.fail_sets = Some(0);
        let err = ensure_agent_ids(t, &seed.d, Some(&seed.q)).unwrap_err();
        assert_eq!(err.to_string(), "tmux set %0 @agent_id failed");
        assert!(identity_lock_path().is_file());
        assert!(!seed.d.join(".ids-v1").exists() && seed.d.join(".ids-journal").is_file());
        assert_eq!(
            snapshot_dir(&seed.d.join(".pre-ids-v1")),
            rebased(&seed.originals, &seed.d, &seed.d.join(".pre-ids-v1"))
        );
        let (parent, child) = (ids(seed, "parent"), ids(seed, "child"));
        assert_ne!(ids(seed, "a111111111111"), "a111111111111");
        assert_eq!(get(seed, &child, "parent"), parent);
        // A second interruption after the live ID was already converted.
        t.fail_sets = Some(1);
        let err = ensure_agent_ids(t, &seed.d, Some(&seed.q)).unwrap_err();
        assert_eq!(err.to_string(), "tmux set %0 @closed failed");
        assert!(!seed.d.join(".ids-v1").exists());
        t.fail_sets = None;
        ensure_agent_ids(t, &seed.d, Some(&seed.q)).unwrap();
        assert!(seed.d.join(".ids-v1").is_file() && !seed.d.join(".ids-journal").exists());
        assert_eq!(fs::read(seed.d.join(".ids-v1")).unwrap(), b"1\n");
    }

    #[test]
    fn agent_ids_crash_recovery_records_options_and_metadata() {
        let seed = seed("recovery");
        let mut t = live_fake();
        crash_twice_then_finish(&seed, &mut t);
        let live = String::from_utf8(t.opt("%0", "@agent_id")).unwrap();
        assert!(valid_agent_id(&live) && t.opt("%1", "@agent_id").is_empty());
        let (parent, child, shape) = (
            ids(&seed, "parent"),
            ids(&seed, "child"),
            ids(&seed, "a111111111111"),
        );
        assert_eq!(ids(&seed, "live"), live);
        assert_eq!(get(&seed, &live, "id"), "live-conversation");
        assert_eq!(get(&seed, &live, "extra"), "a=b");
        assert_eq!(get(&seed, &parent, "id"), "parent-conversation");
        assert_eq!(get(&seed, &child, "parent_name"), "parent");
        assert_eq!(get(&seed, &shape, "parent"), child);
        assert_eq!(get(&seed, &shape, "id"), "id-shaped-conversation");
        let orphan = ids(&seed, "orphan");
        assert_eq!(
            (
                get(&seed, &orphan, "parent").as_str(),
                get(&seed, &orphan, "parent_name").as_str()
            ),
            ("", "missing")
        );
        assert_eq!(
            get(&seed, &ids(&seed, "recovered-child"), "parent"),
            "a222222222222"
        );
        assert_eq!(get(&seed, "a222222222222", "id"), "recovered-conversation");
        assert_eq!(
            t.opt("%0", "@closed"),
            format!("{parent} {child} {shape}").into_bytes()
        );
        queue_converted(&seed, &live, &parent, &child);
        idempotent_rerun(&seed, &mut t);
    }

    fn queue_converted(seed: &Seed, live: &str, parent: &str, child: &str) {
        let meta = |n: &str| fs::read_to_string(seed.q.join(SOCK).join(n)).unwrap();
        assert!(meta("1.meta").contains(&format!("\nfrom_id={live}\nto_id={child}\n")));
        assert!(meta("2.meta").contains(&format!("\nfrom_id={parent}\n")));
        assert_eq!(meta("1.msg"), "body stays untouched\n");
        assert_eq!(meta("2.undelivered"), "undelivered body\n");
        let flat: BTreeMap<_, _> = snapshot_dir(&seed.q)
            .into_iter()
            .filter(|(p, _)| seed.flat.contains_key(p))
            .collect();
        assert_eq!(flat, seed.flat, "flat-root legacy queues untouched");
        assert!(
            !seed.d.join(".pre-ids-v1/nested").exists()
                && !seed.d.join(".pre-ids-v1/.pre-ids-v1.interrupted").exists()
        );
    }

    fn idempotent_rerun(seed: &Seed, t: &mut Fake) {
        let (records, queue) = (snapshot_dir(&seed.d), snapshot_dir(&seed.q));
        // The marker fast path runs no tmux command and takes no lock.
        t.forbid = true;
        ensure_agent_ids(t, &seed.d, Some(&seed.q)).unwrap();
        migrate_agent_ids_locked(t, &seed.d, Some(&seed.q)).unwrap();
        assert_eq!(
            (snapshot_dir(&seed.d), snapshot_dir(&seed.q)),
            (records, queue)
        );
        assert_eq!(
            snapshot_dir(&seed.d.join(".pre-ids-v1")),
            rebased(&seed.originals, &seed.d, &seed.d.join(".pre-ids-v1"))
        );
    }

    #[test]
    fn agent_ids_second_server_migrates_only_its_own_queue() {
        let seed = seed("other");
        let other = seed
            .d
            .parent()
            .unwrap()
            .with_file_name("agent-ids-other-test")
            .join("sessions");
        write(&other.join("parent"), "id=other-parent-conversation\n");
        write(
            &seed.q.join("agent-ids-other-test/1.meta"),
            "from_name=live\nto_name=parent\n",
        );
        let mut t = Fake::with(&[("%0", &[("@agent", "live")])]);
        let before = snapshot_dir(&seed.q.join(SOCK));
        ensure_agent_ids(&mut t, &other, Some(&seed.q)).unwrap();
        let meta = fs::read_to_string(seed.q.join("agent-ids-other-test/1.meta")).unwrap();
        assert!(meta.lines().any(|l| l.starts_with("to_id=a")));
        assert_eq!(snapshot_dir(&seed.q.join(SOCK)), before);
        let flat: BTreeMap<_, _> = snapshot_dir(&seed.q)
            .into_iter()
            .filter(|(p, _)| seed.flat.contains_key(p))
            .collect();
        assert_eq!(flat, seed.flat);
    }

    #[test]
    fn agent_ids_reopen_restores_one_identity_and_refuses_theft() {
        let tree = tree("ensure");
        let d = tree.0.join("sessions");
        let live = "a0000000000a1";
        let mut t = Fake::with(&[
            ("%0", &[("@agent", "live"), ("@agent_id", live)]),
            ("%2", &[]),
            ("%3", &[("@shell", "1")]),
        ]);
        // A valid existing identity needs no lock and no write.
        assert_eq!(
            ensure_agent_id(&mut t, &d, b"%0", "", false)
                .unwrap()
                .as_deref(),
            Some(live)
        );
        assert_eq!(
            ensure_agent_id(&mut t, &d, b"%0", "a0000000000b2", false).unwrap(),
            None,
            "adopted another identity"
        );
        assert_eq!(
            ensure_agent_id(&mut t, &d, b"%2", live, false).unwrap(),
            None,
            "live identity cannot reopen twice"
        );
        let restored = "a0000000000b2";
        assert_eq!(
            ensure_agent_id(&mut t, &d, b"%2", restored, false)
                .unwrap()
                .as_deref(),
            Some(restored)
        );
        assert_eq!(t.opt("%2", "@agent_id"), restored.as_bytes());
        assert_eq!(
            ensure_agent_id(&mut t, &d, b"%2", "bad", false).unwrap(),
            None
        );
        assert_eq!(
            ensure_agent_id(&mut t, &d, b"%3", "", false).unwrap(),
            None,
            "shell panes get no ID"
        );
        assert_eq!(
            ensure_agent_id(&mut t, &d, b"%9", "", false).unwrap(),
            None,
            "closed pane"
        );
        assert!(t.opt("%3", "@agent_id").is_empty());
    }

    #[test]
    fn lifecycle_ids_reused_name_gets_a_new_id() {
        let tree = tree("fresh");
        let d = tree.0.join("sessions");
        let old = "a0000000000c3";
        write(
            &d.join(old),
            &format!("agent_id={old}\nname=shared\nid=old-conversation\n"),
        );
        let mut t = Fake::with(&[
            ("%4", &[("@agent", "shared")]),
            ("%5", &[]),
            ("%6", &[("@agent_id", "junk")]),
        ]);
        let fresh = ensure_agent_id(&mut t, &d, b"%4", "", false)
            .unwrap()
            .unwrap();
        assert!(valid_agent_id(&fresh) && fresh != old);
        assert!(t.opt("%4", "@codex_wrapper_id").is_empty());
        assert_eq!(
            get_record(&d, old, "id"),
            "old-conversation",
            "old conversation preserved"
        );
        let wrapped = ensure_agent_id(&mut t, &d, b"%5", "", true)
            .unwrap()
            .unwrap();
        assert_eq!(t.opt("%5", "@codex_wrapper_id"), wrapped.as_bytes());
        assert_ne!(wrapped, fresh);
        let replaced = ensure_agent_id(&mut t, &d, b"%6", "", false)
            .unwrap()
            .unwrap();
        assert!(valid_agent_id(&replaced));
        t.fail_sets = Some(0);
        assert_eq!(
            ensure_agent_id(&mut t, Path::new("/nonexistent"), b"%6", "", false)
                .unwrap()
                .as_deref(),
            Some(replaced.as_str())
        );
        t.panes.push((s("%7"), Options::new()));
        assert_eq!(
            ensure_agent_id(&mut t, &d, b"%7", "", false).unwrap(),
            None,
            "a failed write is a plain failure"
        );
    }

    fn get_record(d: &Path, id: &str, key: &str) -> String {
        String::from_utf8(record_get(d, id, key.as_bytes()).unwrap()).unwrap()
    }

    #[test]
    fn agent_ids_names_by_id_and_closed_namesakes() {
        let tree = tree("names");
        let d = tree.0.join("sessions");
        let (one, two) = ("a0000000000d1", "a0000000000d2");
        write(&d.join(one), "name=parent\nnote\nname=later\n");
        write(&d.join(two), "name=parent\n");
        write(&d.join("legacy"), "name=parent\n");
        write(&d.join(".a0000000000d3"), "name=parent\n");
        assert_eq!(record_ids_by_name(&d, b"parent"), [two]);
        write(&d.join(one), "name=parent\nnote\n");
        assert_eq!(
            record_ids_by_name(&d, b"parent"),
            [one, two],
            "closed record labels need not be unique"
        );
        assert_eq!(
            get_record(&d, one, "note"),
            "note",
            "awk quirk: a bare line is its own key"
        );
        assert_eq!(get_record(&d, "a0000000000ff", "name"), "");
        assert_eq!(record_get(&d, "legacy", b"name"), None);
        let mut t = Fake::with(&[("%0", &[("@agent", "renamed"), ("@agent_id", one)])]);
        assert_eq!(agent_name_by_id(&mut t, &d, one), Some(s("renamed")));
        assert_eq!(agent_name_by_id(&mut t, &d, two), Some(s("parent")));
        assert_eq!(agent_name_by_id(&mut t, &d, "nope"), None);
        assert_eq!(find_pane_by_id(&mut t, one), s("%0"));
        assert!(find_pane_by_id(&mut t, "x").is_empty());
        assert_eq!(pane_agent_id(&mut t, b"%8"), (false, Bytes::new()));
    }

    fn turn_fake() -> Fake {
        let opts = |pairs: &[(&str, &str)]| -> Options {
            pairs.iter().map(|(k, v)| (s(k), s(v))).collect()
        };
        let tracked = |state: &str, extra: &[(&str, &str)]| {
            let mut o = opts(&[("@tracked", "1"), ("@state", state)]);
            o.extend(opts(extra));
            o
        };
        let mut zero = tracked("working", &[("@activity", "waiting for a worker")]);
        zero.extend(
            migrate::RETIRED_KEYS
                .iter()
                .map(|k| (s(&format!("@{k}")), s("stale"))),
        );
        let panes = vec![
            (s("%0"), zero),
            (
                s("%1"),
                tracked(
                    "working",
                    &[("@parent", "%0"), ("@activity", "waiting for a peer")],
                ),
            ),
            (s("%2"), tracked("needs_you", &[])),
            (
                s("%3"),
                tracked("needs_you", &[("@explicit_needs_you", "1")]),
            ),
            (s("%4"), tracked("needs_you", &[("@perm_since", "100")])),
            (s("%5"), tracked("needs_you", &[("@asking", "1")])),
            (s("%6"), tracked("working", &[("@activity", "real work")])),
            (
                s("%7"),
                opts(&[("@state", "needs_you"), ("@awaiting", "stale")]),
            ),
        ];
        Fake {
            panes,
            ..Fake::default()
        }
    }

    fn turn_options_settled(t: &Fake) {
        assert!(
            t.opt("%0", "@activity").is_empty() && t.opt("%1", "@activity").is_empty(),
            "waiting activity is removed"
        );
        assert_eq!(
            t.opt("%6", "@activity"),
            s("real work"),
            "ordinary work is preserved"
        );
        for pane in ["%0", "%7"] {
            assert!(
                migrate::RETIRED_KEYS
                    .iter()
                    .all(|k| t.opt(pane, &format!("@{k}")).is_empty()),
                "old keys removed"
            );
        }
    }

    #[test]
    fn state_migration_report_migrates_once() {
        let tree = tree("turn");
        let sessions = tree.0.join("state/tmux-agents/turn/sessions");
        let root = sessions.parent().unwrap();
        write(&root.join("requests/contexts/old"), "old");
        write(&root.join("messages/r0123456789ab.txt"), "retained");
        let mut t = turn_fake();
        let mut settled = Vec::new();
        migrate_turn_state(&mut t, &sessions, &mut |pane, state| {
            settled.push((pane.to_vec(), state.to_owned()))
        })
        .unwrap();
        let expected =
            [("%0", "idle"), ("%1", "done"), ("%2", "idle")].map(|(p, v)| (s(p), v.to_owned()));
        assert_eq!(
            settled, expected,
            "waiting top-level idle, child done, ledger-only attention settles"
        );
        turn_options_settled(&t);
        assert_eq!(t.server[&s("@tmux_agents_state_version")], s("1"));
        assert!(!root.join("requests").exists(), "ledger is deleted");
        assert!(
            root.join("messages/r0123456789ab.txt").is_file(),
            "retained messages survive"
        );
        assert!(root.join(".state-migration.lock").is_file());
        let calls = t.calls.get();
        migrate_turn_state(&mut t, &sessions, &mut |_, _| panic!("migration repeated")).unwrap();
        assert_eq!(
            t.calls.get(),
            calls + 1,
            "migration does not repeat on current server"
        );
    }

    #[test]
    fn identity_lock_is_inherited_by_children_and_fails_without_its_dir() {
        use std::os::unix::io::AsRawFd;
        let root = tree("inherit");
        let path = root.0.join("queue/.identity.lock");
        let file = identity_lock_at(&path, lock::Mode::Shared).unwrap();
        let probe = format!("test -e /dev/fd/{}", file.as_raw_fd());
        let status = std::process::Command::new("/bin/sh")
            .args(["-c", &probe])
            .status()
            .unwrap();
        assert!(status.success(), "child sees the lock fd");
        let blocked = root.0.join("file");
        write(&blocked, "");
        let error = identity_lock_at(&blocked.join("q/.identity.lock"), lock::Mode::Shared);
        let message = error.unwrap_err().to_string();
        assert!(
            message.starts_with(&format!("{}/q: ", blocked.display())),
            "{message}"
        );
    }
}
