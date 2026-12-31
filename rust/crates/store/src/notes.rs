//! Quiet notes, scoped to the server and stable receiver identity. One
//! receiver lock covers publication, snapshots, reading and expiry. JSON
//! records never change. Sequence and read cursor survive retention pruning.
use crate::{
    paths::Paths,
    store::{DirStore, Guard, Store},
};
use std::{
    fs::DirBuilder,
    io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use ta_core::ids::valid_agent_id;

mod record;
mod view;
pub use record::{clock, fast_count, perl_num, Note};
use record::{digits, hex_id, numify, parse_note, record_name};
pub use view::{digest, first_line, listing, senders, snapshot, summary, Sender};

const RETENTION: f64 = 604800.0;

/// `Refused` is the shell helper's return 1, `Died` is Perl's die (exit 255).
#[derive(Debug, PartialEq)]
pub enum Error {
    Refused(Option<String>),
    Died(String),
}
impl Error {
    pub fn status(&self) -> u8 {
        match self {
            Self::Refused(_) => 1,
            Self::Died(_) => 255,
        }
    }
    pub fn message(&self) -> Option<&str> {
        match self {
            Self::Refused(message) => message.as_deref(),
            Self::Died(message) => Some(message),
        }
    }
}
pub type Result<T> = std::result::Result<T, Error>;
pub fn died(context: &str, error: io::Error) -> Error {
    Error::Died(format!("{context}: {}", strerror(&error)))
}
fn strerror(error: &io::Error) -> String {
    let text = error.to_string();
    text.split(" (os error")
        .next()
        .unwrap_or_default()
        .to_owned()
}

pub fn notes_dir(paths: &Paths) -> PathBuf {
    let sessions = paths.sessions_dir();
    sessions.parent().unwrap_or(Path::new("")).join("notes")
}

pub fn now() -> f64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_micros() as f64 / 1e6
}

fn counter(store: &dyn Store, key: &str) -> Result<u64> {
    let Some(raw) = store.get(key).map_err(|e| died("notes counter", e))? else {
        return Ok(0);
    };
    let text = String::from_utf8_lossy(&raw);
    let value = text.trim_end_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    if !digits(value, false) {
        return Err(Error::Died("invalid notes counter".into()));
    }
    Ok(value.parse().unwrap_or(u64::MAX))
}

fn put(store: &dyn Store, key: &str, data: &[u8]) -> Result<()> {
    store.put(key, data).map_err(|e| died("notes write", e))
}

/// The receiver directory, created as the shell helper does before Perl runs.
pub fn prepare(paths: &Paths, receiver: &str) -> Result<PathBuf> {
    if !valid_agent_id(receiver) {
        return Err(Error::Refused(None));
    }
    let dir = notes_dir(paths).join(receiver);
    let made = DirBuilder::new().recursive(true).mode(0o700).create(&dir);
    made.map_err(|e| {
        let text = format!("mkdir: {}: {}", dir.display(), strerror(&e));
        Error::Refused(Some(text))
    })?;
    Ok(dir)
}

pub struct NewNote<'a> {
    pub from_id: &'a str,
    pub from_name: &'a str,
    pub message_id: &'a str,
    pub at: Option<&'a str>,
    pub text: &'a str,
}
impl NewNote<'_> {
    fn record(&self, id: u64, at: f64) -> String {
        // Fields in key order, as every JSON record is written.
        #[derive(serde::Serialize)]
        struct Stored<'a> {
            at: ta_core::json::Value,
            from_id: &'a str,
            from_name: &'a str,
            id: u64,
            message_id: &'a str,
            text: &'a str,
        }
        let stored = Stored {
            at: ta_core::json::number(perl_num(at)),
            from_id: self.from_id,
            from_name: self.from_name,
            id,
            message_id: self.message_id,
            text: self.text,
        };
        serde_json::to_string(&stored).unwrap_or_default()
    }
}

/// One receiver's notes: a JSON file per note plus `.sequence` and
/// `.cursor`, all under the receiver's `.lock`.
pub struct Inbox {
    _lock: Guard,
    store: Box<dyn Store>,
    sequence: u64,
    cursor: u64,
    notes: Vec<Note>,
}

impl Inbox {
    /// Lock the receiver directory, read both counters and prune expired records.
    pub fn open(dir: PathBuf) -> Result<Self> {
        Self::open_in(Box::new(DirStore::new(dir)))
    }

    /// The same over any store rooted at the receiver.
    pub fn open_in(store: Box<dyn Store>) -> Result<Self> {
        let lock = store.lock(".lock").map_err(|e| match e.kind() {
            io::ErrorKind::TimedOut => Error::Died(e.to_string()),
            _ => died("notes lock", e),
        })?;
        let sequence = counter(&*store, ".sequence")?;
        let cursor = counter(&*store, ".cursor")?;
        let notes = load(&*store, now())?;
        Ok(Self {
            _lock: lock,
            store,
            sequence,
            cursor,
            notes,
        })
    }

    pub fn advance(&mut self, through: &str) -> Result<()> {
        if !digits(through, false) {
            return Err(Error::Died("invalid note cutoff".into()));
        }
        let through: u64 = through.trim_end().parse().unwrap_or(u64::MAX);
        let through = through.min(self.sequence);
        if through > self.cursor {
            put(&*self.store, ".cursor", through.to_string().as_bytes())?;
            self.cursor = through;
        }
        Ok(())
    }

    pub fn publish(&mut self, note: &NewNote) -> Result<()> {
        if !hex_id(
            note.message_id
                .strip_suffix('\n')
                .unwrap_or(note.message_id),
        ) {
            return Err(Error::Died("invalid note ID".into()));
        }
        // Publication time is display/filter data; sequence is the read boundary.
        let at = match note.at.filter(|at| !at.is_empty()) {
            None => now(),
            Some(at) if digits(at, true) => numify(at),
            Some(_) => return Err(Error::Died("invalid note timestamp".into())),
        };
        if self.notes.iter().any(|n| n.message_id == note.message_id) {
            return Err(Error::Died("note already exists".into()));
        }
        // Reserve first: an interrupted publication may leave a gap, never reuse.
        let id = self.sequence + 1;
        put(&*self.store, ".sequence", id.to_string().as_bytes())?;
        self.sequence = id;
        let cursor = self
            .store
            .get(".cursor")
            .map_err(|e| died("notes counter", e))?;
        if cursor.is_none() {
            put(&*self.store, ".cursor", self.cursor.to_string().as_bytes())?;
        }
        let name = format!("{id:020}-{}.json", note.message_id);
        put(&*self.store, &name, note.record(id, at).as_bytes())
    }

    /// Notes after a publication-time cutoff, unread only unless `all`.
    pub fn select(&self, after: &str, all: bool) -> Vec<Note> {
        let after = numify(after);
        let unread = |n: &&Note| all || n.id > self.cursor as f64;
        let mut notes: Vec<Note> = self
            .notes
            .iter()
            .filter(|n| n.at > after)
            .filter(unread)
            .cloned()
            .collect();
        notes.sort_by(|a, b| a.id.total_cmp(&b.id));
        notes
    }
}

fn load(store: &dyn Store, now: f64) -> Result<Vec<Note>> {
    let names = store.keys("").map_err(|e| died("notes directory", e))?;
    let mut notes = Vec::new();
    for name in names.iter().filter(|name| record_name(name)) {
        let raw = store.get(name).ok().flatten();
        let Some(note) = raw.and_then(|raw| parse_note(&raw)) else {
            continue;
        };
        if note.at < now - RETENTION {
            let _ = store.delete(name);
            continue;
        }
        notes.push(note);
    }
    Ok(notes)
}

/// `notes_write`: an empty note is refused before the receiver lock.
pub fn write(paths: &Paths, receiver: &str, note: &NewNote) -> Result<()> {
    let dir = prepare(paths, receiver)?;
    if note.text.is_empty() {
        return Err(Error::Died("empty note".into()));
    }
    Inbox::open(dir)?.publish(note)
}

pub fn mark_read(paths: &Paths, receiver: &str, through: &str) -> Result<()> {
    Inbox::open(prepare(paths, receiver)?)?.advance(through)
}

pub fn unread(paths: &Paths, receiver: &str, after: &str) -> Result<Vec<Note>> {
    Ok(Inbox::open(prepare(paths, receiver)?)?.select(after, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MemStore;
    use std::{fs, sync::Arc};

    #[test]
    fn inbox_in_memory_publishes_prunes_and_advances() {
        let mem = Arc::new(MemStore::new());
        let old = r#"{"at":1,"from_id":"a000000000001","from_name":"b","id":1,"message_id":"m00","text":"old"}"#;
        mem.put("00000000000000000001-m00.json", old.as_bytes())
            .unwrap();
        mem.put(".sequence", b"1").unwrap();
        let mut inbox = Inbox::open_in(Box::new(mem.clone())).unwrap();
        assert!(
            mem.get("00000000000000000001-m00.json").unwrap().is_none(),
            "expired note kept"
        );
        inbox.publish(&note("m01", "b", None, "one")).unwrap();
        let keys: Vec<String> = mem.dump().into_keys().collect();
        assert_eq!(
            keys,
            [".cursor", ".sequence", "00000000000000000002-m01.json"]
        );
        assert_eq!(mem.get(".cursor").unwrap().unwrap(), b"0");
        drop(inbox);
        let mut inbox = Inbox::open_in(Box::new(mem.clone())).unwrap();
        assert_eq!(inbox.select("0", false).len(), 1);
        assert!(inbox.publish(&note("m01", "b", None, "again")).is_err());
        inbox.advance("9").unwrap();
        assert_eq!(mem.get(".cursor").unwrap().unwrap(), b"2");
        assert!(inbox.select("0", false).is_empty());
    }

    fn store(tag: &str) -> (PathBuf, Paths) {
        let root = std::env::temp_dir().join(format!("ta-notes-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let paths = Paths::new(root.clone(), None, "/tmp/x/sock,1,0".into());
        (root, paths)
    }
    fn note<'a>(id: &'a str, name: &'a str, at: Option<&'a str>, text: &'a str) -> NewNote<'a> {
        NewNote {
            from_id: "a000000000001",
            from_name: name,
            message_id: id,
            at,
            text,
        }
    }
    const RECEIVER: &str = "a00000000000f";

    #[test]
    fn publish_select_and_cursor() {
        let (root, paths) = store("cycle");
        let now = perl_num(now().floor());
        let old = perl_num(now.parse::<f64>().unwrap() - 7200.0);
        let expired = perl_num(now.parse::<f64>().unwrap() - 604801.0);
        write(&paths, RECEIVER, &note("m01", "b", Some(&now), "one\nmore")).unwrap();
        write(&paths, RECEIVER, &note("m02", "a", Some(&old), "two")).unwrap();
        write(&paths, RECEIVER, &note("m03", "b", Some(&expired), "gone")).unwrap();
        let dir = prepare(&paths, RECEIVER).unwrap();
        assert_eq!(
            dir,
            root.join(".local/state/tmux-agents/sock/notes")
                .join(RECEIVER)
        );
        let record = fs::read_to_string(dir.join("00000000000000000001-m01.json")).unwrap();
        let expect = format!(
            r#"{{"at":{now},"from_id":"a000000000001","from_name":"b","id":1,"message_id":"m01","text":"one\nmore"}}"#
        );
        assert_eq!(record, expect);
        assert_eq!(fs::read_to_string(dir.join(".sequence")).unwrap(), "3");
        assert_eq!(fs::read_to_string(dir.join(".cursor")).unwrap(), "0");
        assert_eq!(fast_count(&dir), 3);
        let unread = unread(&paths, RECEIVER, "0").unwrap();
        assert_eq!(unread.len(), 2, "expired record pruned");
        assert!(!dir.join("00000000000000000003-m03.json").exists());
        assert_eq!(fast_count(&dir), 2);
        let recent = Inbox::open(dir.clone()).unwrap().select(&old, true);
        assert_eq!(recent.len(), 1);
        mark_read(&paths, RECEIVER, "9").unwrap();
        assert_eq!(
            fs::read_to_string(dir.join(".cursor")).unwrap(),
            "3",
            "clamped to sequence"
        );
        mark_read(&paths, RECEIVER, "1").unwrap();
        assert_eq!(
            fs::read_to_string(dir.join(".cursor")).unwrap(),
            "3",
            "never rewinds"
        );
        assert_eq!(fast_count(&dir), 0);
        assert!(Inbox::open(dir.clone())
            .unwrap()
            .select("0", false)
            .is_empty());
        assert_eq!(Inbox::open(dir).unwrap().select("0", true).len(), 2);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn refusals() {
        let (root, paths) = store("refuse");
        assert_eq!(
            write(&paths, "bad", &note("m1", "a", None, "x")),
            Err(Error::Refused(None))
        );
        let died = |m: &str| Err(Error::Died(m.into()));
        assert_eq!(
            write(&paths, RECEIVER, &note("m1", "a", None, "")),
            died("empty note")
        );
        assert_eq!(
            write(&paths, RECEIVER, &note("x1", "a", None, "x")),
            died("invalid note ID")
        );
        let bad_at = note("m1", "a", Some("1.2.3"), "x");
        assert_eq!(
            write(&paths, RECEIVER, &bad_at),
            died("invalid note timestamp")
        );
        write(&paths, RECEIVER, &note("m1", "a", None, "x")).unwrap();
        assert_eq!(
            write(&paths, RECEIVER, &note("m1", "a", None, "y")),
            died("note already exists")
        );
        assert_eq!(
            mark_read(&paths, RECEIVER, "-1"),
            died("invalid note cutoff")
        );
        let dir = prepare(&paths, RECEIVER).unwrap();
        fs::write(dir.join(".cursor"), "x").unwrap();
        assert_eq!(
            unread(&paths, RECEIVER, "0").err(),
            Some(Error::Died("invalid notes counter".into()))
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn views_match_perl() {
        let (root, paths) = store("views");
        let base = now().floor();
        let at = |d: f64| perl_num(base + d);
        let long = "\u{4e2d}".repeat(90) + "\nsecond";
        write(&paths, RECEIVER, &note("m1", "zed", Some(&at(0.0)), "z1")).unwrap();
        write(&paths, RECEIVER, &note("m2", "amy", Some(&at(2.5)), &long)).unwrap();
        write(
            &paths,
            RECEIVER,
            &note("m3", "amy", Some(&at(1.0)), "a2\r\nx"),
        )
        .unwrap();
        let notes = unread(&paths, RECEIVER, "0").unwrap();
        let short = "\u{4e2d}".repeat(80) + "...";
        let snap = format!(
            r#"{{"count":3,"latest":"a2","latest_at":{},"latest_from":"amy","latest_id":3,"senders":[{{"count":2,"latest":"a2","latest_at":{},"name":"amy"}},{{"count":1,"latest":"z1","latest_at":{},"name":"zed"}}]}}"#,
            at(1.0),
            at(1.0),
            at(0.0)
        ) + "\n";
        assert_eq!(snapshot(&notes), snap);
        let c = |d: f64| clock(base + d);
        assert_eq!(
            summary(&notes, "me"),
            format!("agent notes: 3 unread; amy (2), latest {}: a2; zed (1), latest {}: z1. Read with: tmux-notes --from me\n", c(1.0), c(0.0))
        );
        assert_eq!(summary(&[], "me"), "");
        assert_eq!(
            listing(&notes),
            format!(
                "amy:\n  {} 3 [m3] a2\r\nx\n  {} 2 [m2] {long}\n zed:\n  {} 1 [m1] z1\n",
                c(1.0),
                c(2.5),
                c(0.0)
            )
            .replace("\n zed", "\nzed")
        );
        assert_eq!(
            digest(&notes, base, "me", true),
            format!("Continuing from last update ... 3 agent notes since {}: amy (2): a2; zed (1): z1. Read with: tmux-notes --from me --all --keep-unread", c(0.0))
        );
        assert_eq!(first_line(&long), short);
        fs::remove_dir_all(root).unwrap();
    }
}
