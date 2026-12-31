//! Server-scoped registry records (`bin/tmux_agents_core.py` `read_record`,
//! `reconcile`, `snapshot`, `registry_rows`, `projected_rows`,
//! `registrations` and the registry branches of `main`).
//!
//! Records keep Python dict semantics: insertion-ordered keys, values compared
//! as Python compares them. tmux is reached only through [`Panes`], so this
//! crate never runs it. Anything Python would turn into a traceback, or bytes
//! this port cannot reproduce exactly, is [`Error::Decline`]: the caller hands
//! the invocation to Python before printing. Writes made before a decline are
//! the idempotent snapshot writes Python repeats.

pub mod agent;
mod options;
mod rows;
mod snapshot;
mod value;

pub use agent::{write_path as write_record, Agent};
pub use options::{record_options, record_options_at};
pub use rows::{projected_rows, registrations, registry_rows, Probe};
pub use snapshot::{reconcile, snapshot};
#[cfg(test)]
use value::text;
pub use value::{clean, dumps, get, map_eq, put, py_eq, py_str, read_record, string, truthy};

use crate::atomic;
use std::io;
use ta_core::json::Value;

/// A Python dict with string keys.
pub type Map = ta_core::json::Map<String, Value>;

#[derive(Debug)]
pub enum Error {
    /// Let Python run this invocation.
    Decline,
    /// tmux failed; its stderr is the message.
    Tmux(String),
    Io(io::Error),
}
impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
impl From<atomic::ReplaceError> for Error {
    fn from(error: atomic::ReplaceError) -> Self {
        match error {
            atomic::ReplaceError::TemporaryRecordError(e) | atomic::ReplaceError::Io(e) => {
                Self::Io(e)
            }
        }
    }
}
pub type Result<T> = std::result::Result<T, Error>;

/// Registry option keys and their pane options, in `OPTIONS` order.
pub const OPTIONS: [(&str, &str); 19] = [
    ("name", "@agent"),
    ("perm_since", "@perm_since"),
    ("state", "@state"),
    ("parent", "@parent"),
    ("activity", "@activity"),
    ("attention_since", "@attention_since"),
    ("msg_waiting_since", "@msg_waiting_since"),
    ("state_since", "@state_since"),
    ("worked", "@worked"),
    ("last_turn", "@last_turn"),
    ("turns", "@turns"),
    ("turn_start", "@turn_start"),
    ("started", "@started"),
    ("member", "@member"),
    ("tracked", "@tracked"),
    ("role", "@role"),
    ("mission", "@mission"),
    ("peers", "@peers"),
    ("last_requester", "@last_requester"),
];
pub const PROCESS: [(&str, &str); 5] = [
    ("agent_id", "@agent_id"),
    ("pid", "pane_pid"),
    ("kind", "pane_current_command"),
    ("cwd", "pane_current_path"),
    ("session", "session_name"),
];
const TAIL: [(&str, &str); 3] = [
    ("dead", "pane_dead"),
    ("shell", "@shell"),
    ("pane_in_mode", "pane_in_mode"),
];
/// Common columns of the picker and board.
pub const COLUMNS: [(usize, &str); 15] = [
    (2, "name"),
    (4, "perm_since"),
    (5, "state"),
    (6, "parent"),
    (8, "activity"),
    (11, "attention_since"),
    (12, "msg_waiting_since"),
    (15, "state_since"),
    (16, "worked"),
    (17, "last_turn"),
    (18, "turns"),
    (19, "turn_start"),
    (20, "started"),
    (21, "member"),
    (22, "tracked"),
];

/// `FIELDS`: every live key and its tmux format field, in snapshot order.
pub fn fields() -> impl Iterator<Item = (&'static str, &'static str)> {
    PROCESS.into_iter().chain(OPTIONS).chain(TAIL)
}

/// `KEYS.get(k, k)`: a tmux field name back to its live key.
pub fn key_of(field: &str) -> &str {
    fields()
        .find(|(_, f)| *f == field)
        .map_or(field, |(key, _)| key)
}

/// `OPTIONS.values()` membership.
pub fn is_option(option: &str) -> bool {
    OPTIONS.iter().any(|(_, o)| *o == option)
}

/// One pane of a snapshot: `(pane, live, view)`. An empty pane is an
/// already projected board row.
#[derive(Clone, Debug)]
pub struct Row {
    pub pane: String,
    pub live: Map,
    pub view: String,
}

/// The tmux side of a snapshot.
pub trait Panes {
    /// `pane_rows(projection, pane)`, with live values in [`fields`] order.
    fn rows(&mut self, projection: &str, pane: &str) -> Result<Vec<Row>>;
    /// `set_options`: the updated live keys and values.
    fn set(
        &mut self,
        target: &str,
        changes: &[String],
        unset: bool,
    ) -> Result<Vec<(String, String)>>;
}

/// Arguments `set_options` accepts; Python raises on anything else.
pub fn valid_changes(target: &str, changes: &[String], unset: bool) -> bool {
    let pane = target
        .strip_prefix('%')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    let stride = if unset { 1 } else { 2 };
    pane && !changes.is_empty()
        && changes.len().is_multiple_of(stride)
        && changes.chunks(stride).all(|pair| {
            is_option(&pair[0]) && !pair.get(1).is_some_and(|v| v.contains(['\r', '\n', '\t']))
        })
}

/// Arguments of `snapshot`.
#[derive(Default)]
pub struct Snap<'a> {
    pub projection: &'a str,
    pub target: &'a str,
    pub changes: &'a [String],
    pub unset: bool,
    pub read: &'a str,
    pub links: bool,
    pub held: bool,
}

/// Records keyed by pane, or by agent ID for direct registrations.
pub type Records = Vec<(String, Map)>;

#[cfg(test)]
mod tests {
    use super::rows::{pid_of, splice};
    use super::snapshot::record_files;
    use super::value::{canonical, py_split};
    use super::*;
    use crate::lock;
    use std::cell::RefCell;
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    /// An in-memory tmux: pane options are the live values.
    struct Fake {
        panes: Vec<(String, Map)>,
        calls: RefCell<Vec<String>>,
    }

    fn pane(id: &str, aid: &str, pid: &str) -> (String, Map) {
        let mut live: Map = fields().map(|(k, _)| (k.to_owned(), text(""))).collect();
        put(&mut live, "agent_id", text(aid));
        put(&mut live, "pid", text(pid));
        put(&mut live, "kind", text("cat"));
        put(&mut live, "cwd", text("/work"));
        put(&mut live, "session", text("s"));
        put(&mut live, "dead", text("0"));
        put(&mut live, "pane_in_mode", text("0"));
        (id.to_owned(), live)
    }

    impl Panes for Fake {
        fn rows(&mut self, _projection: &str, pane: &str) -> Result<Vec<Row>> {
            self.calls.borrow_mut().push(format!("rows {pane}"));
            Ok(self
                .panes
                .iter()
                .filter(|(id, _)| pane.is_empty() || id == pane)
                .map(|(id, live)| Row {
                    pane: id.clone(),
                    live: live.clone(),
                    view: String::new(),
                })
                .collect())
        }
        fn set(
            &mut self,
            target: &str,
            changes: &[String],
            unset: bool,
        ) -> Result<Vec<(String, String)>> {
            assert!(valid_changes(target, changes, unset));
            self.calls.borrow_mut().push(format!("set {target}"));
            let stride = if unset { 1 } else { 2 };
            let live = &mut self
                .panes
                .iter_mut()
                .find(|(id, _)| id == target)
                .unwrap()
                .1;
            let mut updated = Vec::new();
            for pair in changes.chunks(stride) {
                let key = key_of(&pair[0]).to_owned();
                let value = pair.get(1).cloned().unwrap_or_default();
                put(live, &key, text(&value));
                updated.push((key, value));
            }
            Ok(updated)
        }
    }

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn tempdir(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("ta-registry-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("registry")).unwrap();
        Dir(dir)
    }

    const PARENT: &str = "a000000000001";
    const CHILD: &str = "a000000000002";

    fn fake() -> Fake {
        Fake {
            panes: vec![pane("%0", PARENT, "100"), pane("%1", CHILD, "101")],
            calls: RefCell::new(Vec::new()),
        }
    }
    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }
    fn set(root: &Path, tmux: &mut Fake, target: &str, changes: &[&str], unset: bool) {
        let changes = args(changes);
        let snap = Snap {
            target,
            changes: &changes,
            unset,
            ..Snap::default()
        };
        snapshot(root, tmux, &snap).unwrap();
    }
    fn record(root: &Path, aid: &str) -> Map {
        read_record(&root.join(format!("{aid}.json"))).unwrap()
    }
    fn write(root: &Path, record: &[(String, Value)]) {
        let record: Map = record.iter().cloned().collect();
        let aid = string(&record, "agent_id").unwrap();
        fs::write(root.join(format!("{aid}.json")), dumps(&record)).unwrap();
    }

    // agents-core.sh: agent_set, agent_unset and agent_get round trip.
    #[test]
    fn set_unset_and_links() {
        let dir = tempdir("set");
        let root = dir.0.join("registry");
        let mut tmux = fake();
        set(
            &root,
            &mut tmux,
            "%0",
            &["@agent", "main", "@peers", "%1"],
            false,
        );
        let changes = [
            "@agent", "child", "@peers", "%0", "@parent", "%0", "@state", "working",
        ];
        set(&root, &mut tmux, "%1", &changes, false);
        set(
            &root,
            &mut tmux,
            "%1",
            &["@tracked", "1", "@member", "1"],
            false,
        );
        set(&root, &mut tmux, "%0", &["@agent", "renamed"], false);
        set(&root, &mut tmux, "%1", &["@member"], true);
        let child = record(&root, CHILD);
        assert_eq!(string(&child, "parent").unwrap(), PARENT);
        assert_eq!(
            get(&child, "peers"),
            Some(&Value::Array(vec![text(PARENT)]))
        );
        assert_eq!(string(&child, "member").unwrap(), "");
        assert_eq!(string(&child, "address").unwrap(), "tmux:%1");
        // A read resolves links to panes and writes nothing.
        let before = fs::read(root.join(format!("{CHILD}.json"))).unwrap();
        let snap = Snap {
            read: "%1",
            links: true,
            ..Snap::default()
        };
        let (rows, records) = snapshot(&root, &mut tmux, &snap).unwrap();
        assert_eq!(records.len(), 1);
        let live = &rows.iter().find(|r| r.pane == "%1").unwrap().live;
        for (key, want) in [("parent", "%0"), ("peers", "%0"), ("state", "working")] {
            assert_eq!(string(live, key).unwrap(), want);
        }
        assert_eq!(
            fs::read(root.join(format!("{CHILD}.json"))).unwrap(),
            before
        );
        assert_eq!(string(&record(&root, PARENT), "name").unwrap(), "renamed");
    }

    // agents_core.py: test_file_and_stale_process.
    #[test]
    fn file_changes_survive_until_the_process_changes() {
        let dir = tempdir("file");
        let root = dir.0.join("registry");
        let mut tmux = fake();
        set(&root, &mut tmux, "%0", &["@agent", "renamed"], false);
        let mut row = record(&root, PARENT);
        put(&mut row, "name", text("from-file"));
        write(&root, &row.clone().into_iter().collect::<Vec<_>>());
        let mut name = || {
            let (_, records) = snapshot(&root, &mut tmux, &Snap::default()).unwrap();
            string(&records[0].1, "name").unwrap().to_owned()
        };
        assert_eq!(name(), "from-file");
        put(&mut row, "pid", text("0"));
        write(&root, &row.clone().into_iter().collect::<Vec<_>>());
        assert_eq!(name(), "renamed");
    }

    // L2b: an option writer records the field; the next snapshot agrees,
    // and a later live change still wins.
    #[test]
    fn recorded_options_agree_with_the_next_snapshot() {
        let dir = tempdir("options");
        let root = dir.0.join("registry");
        let mut tmux = fake();
        set(&root, &mut tmux, "%1", &["@state", "idle"], false);
        put(&mut tmux.panes[1].1, "state", text("working"));
        assert!(record_options_at(&root, "%1", None, &[("@state", "working")]).unwrap());
        let before = record(&root, CHILD);
        assert_eq!(string(&before, "state").unwrap(), "working");
        snapshot(&root, &mut tmux, &Snap::default()).unwrap();
        assert!(map_eq(&record(&root, CHILD), &before));
        put(&mut tmux.panes[1].1, "state", text("done"));
        let (_, records) = snapshot(&root, &mut tmux, &Snap::default()).unwrap();
        let child = &records.iter().find(|(p, _)| p == "%1").unwrap().1;
        assert_eq!(string(child, "state").unwrap(), "done");
    }

    // agents_core.py: test_concurrent_updates, run in sequence; the lock
    // inode stays and other keys survive each writer.
    #[test]
    fn writers_keep_independent_keys_and_lock_inode() {
        use std::os::unix::fs::MetadataExt;
        let dir = tempdir("writers");
        let root = dir.0.join("registry");
        let mut tmux = fake();
        set(
            &root,
            &mut tmux,
            "%1",
            &["@parent", "%0", "@peers", "%0"],
            false,
        );
        let inode = fs::metadata(root.join(".lock")).unwrap().ino();
        set(&root, &mut tmux, "%1", &["@mission", "M119"], false);
        set(&root, &mut tmux, "%1", &["@role", "worker"], false);
        let row = record(&root, CHILD);
        assert_eq!(string(&row, "mission").unwrap(), "M119");
        assert_eq!(string(&row, "role").unwrap(), "worker");
        assert_eq!(string(&row, "parent").unwrap(), PARENT);
        assert_eq!(fs::metadata(root.join(".lock")).unwrap().ino(), inode);
    }

    // agents_core.py: test_lock_free_read_and_timeout. Reads take no lock.
    #[test]
    fn reads_skip_the_lock() {
        let dir = tempdir("lock");
        let root = dir.0.join("registry");
        let mut tmux = fake();
        set(&root, &mut tmux, "%1", &["@state", "working"], false);
        let _held = lock::locked(&root.join(".lock"), true).unwrap();
        let snap = Snap {
            read: "%1",
            ..Snap::default()
        };
        let (rows, _) = snapshot(&root, &mut tmux, &snap).unwrap();
        assert_eq!(string(&rows[0].live, "state").unwrap(), "working");
        assert_eq!(tmux.calls.borrow().last().unwrap(), "rows %1");
    }

    // agents-core.sh: a closed pane's record is pruned; mailbox and unix
    // records stay; dead or shell panes have no record.
    #[test]
    fn prune_and_retained_records() {
        let dir = tempdir("prune");
        let root = dir.0.join("registry");
        let mut tmux = fake();
        snapshot(&root, &mut tmux, &Snap::default()).unwrap();
        let mail = "a00000000000a";
        let unix = "a00000000000b";
        for (aid, address) in [
            (mail, format!("mailbox:{mail}")),
            (unix, "unix:/none".into()),
        ] {
            write(
                &root,
                &[
                    ("agent_id".into(), text(aid)),
                    ("address".into(), text(&address)),
                ],
            );
        }
        fs::write(root.join("a00000000000c.json"), "not json").unwrap();
        tmux.panes.remove(1);
        put(&mut tmux.panes[0].1, "shell", text("1"));
        let (_, records) = snapshot(&root, &mut tmux, &Snap::default()).unwrap();
        assert!(records.is_empty());
        let mut left: Vec<_> = record_files(&root).into_iter().map(|(_, s)| s).collect();
        left.sort();
        assert_eq!(left, [mail, unix]);
    }

    // registrations: a dead wrapper goes offline and leaves the live list.
    #[test]
    fn registrations_mark_dead_processes() {
        let dir = tempdir("reg");
        let root = dir.0.join("registry");
        let socket = dir.0.join("run");
        fs::create_dir(&socket).unwrap();
        let aid = "a00000000000d";
        let sock = socket.join(format!("{aid}.sock"));
        fs::write(&sock, "").unwrap();
        write(
            &root,
            &[
                ("agent_id".into(), text(aid)),
                ("address".into(), text(&format!("unix:{}", sock.display()))),
                ("alive".into(), Value::Bool(true)),
                ("name".into(), text("direct")),
                ("peers".into(), Value::Array(vec![text(PARENT)])),
                ("pid".into(), ta_core::json::number("42")),
            ],
        );
        let socket_dir = || Ok(socket.clone());
        let probe = Probe {
            alive: &|pid| Ok(pid == 42),
            socket_dir: &socket_dir,
        };
        // A live pid whose address is not a socket is offline.
        assert!(registrations(&root, &Records::new(), &probe)
            .unwrap()
            .is_empty());
        assert!(!sock.exists());
        let after = fs::read_to_string(root.join(format!("{aid}.json"))).unwrap();
        let tail = r#""alive":false,"name":"direct","peers":[],"pid":null}"#;
        assert!(after.ends_with(tail), "{after}");
    }

    // board --json direct rows: placeholders and the unix agent flag.
    #[test]
    fn direct_rows_projection() {
        let dir = tempdir("direct");
        let root = dir.0.join("direct/registry");
        fs::create_dir_all(&root).unwrap();
        let sock = dir.0.join("s");
        let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        let aid = "a00000000000e";
        write(
            &root,
            &[
                ("agent_id".into(), text(aid)),
                ("address".into(), text(&format!("unix:{}", sock.display()))),
                ("alive".into(), Value::Bool(true)),
                ("name".into(), text("solo")),
                ("pid".into(), ta_core::json::number("7")),
                ("kind".into(), text("codex")),
                ("cwd".into(), text("/a\tb")),
                ("role".into(), text("worker")),
                ("mission".into(), text("M1")),
            ],
        );
        let no_dir = || Ok(PathBuf::from("/nonexistent"));
        let probe = Probe {
            alive: &|_| Ok(true),
            socket_dir: &no_dir,
        };
        let mut tmux = fake();
        let fmt = vec!["#{x}"; 31].join("\t");
        let rows = projected_rows(&root, "board", &fmt, &mut tmux, &probe, false).unwrap();
        drop(listener);
        assert!(tmux.calls.borrow().is_empty());
        assert_eq!(rows.len(), 1);
        let view = &rows[0];
        assert_eq!(&view[..4], ["P", aid, "solo", "0"]);
        assert_eq!(&view[7..11], ["direct", "-", "/a b", "direct"]);
        assert_eq!((view[14].as_str(), view[22].as_str()), (aid, "1"));
        assert_eq!(&view[28..31], ["80", "worker", "M1"]);
    }

    #[test]
    fn python_values() {
        assert!(py_eq(&Value::Bool(true), &ta_core::json::number("1")));
        let a: Map = [("x".into(), text("1")), ("y".into(), text("2"))]
            .into_iter()
            .collect();
        let b: Map = [("y".into(), text("2")), ("x".into(), text("1"))]
            .into_iter()
            .collect();
        assert!(map_eq(&a, &b));
        assert!(!canonical(&ta_core::json::number("1.0")));
        assert!(!canonical(&ta_core::json::number("-0")));
        assert_eq!(py_str(&Value::Bool(false)).unwrap(), "False");
        assert!(matches!(py_str(&Value::Array(vec![])), Err(Error::Decline)));
        let split: Vec<_> = py_split("%1\x1f%2\u{a0}%3  ").collect();
        assert_eq!(split, ["%1", "%2", "%3"]);
        assert_eq!(pid_of(Some(&text(" 12 "))).unwrap(), 12);
        assert!(matches!(pid_of(Some(&text("1.5"))), Err(Error::Decline)));
        let mut view = args(&["a", "b"]);
        splice(&mut view, 29, 31, args(&["r", "m"]));
        assert_eq!(view, ["a", "b", "r", "m"]);
        assert!(valid_changes("%1", &args(&["@agent", "x"]), false));
        assert!(!valid_changes("%1", &args(&["@agent", "x\ty"]), false));
        assert!(!valid_changes("%1", &args(&["@nope", "x"]), false));
        assert!(!valid_changes("1", &args(&["@agent"]), true));
        assert!(!valid_changes("%1", &args(&["@agent"]), false));
    }
}
