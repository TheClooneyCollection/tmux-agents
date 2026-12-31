use crate::{
    atomic::{replace, ReplaceError},
    board_git, lock,
};
mod task_file;

use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use ta_core::mission::{
    cli::{valid, Args, Error, Result},
    record::{self, field, lines, Edits},
};
pub use task_file::{change_tasks, read_tasks};

pub fn read(path: &Path) -> Result<Vec<u8>> {
    match fs::read(path) {
        Ok(v) => Ok(ta_core::mission::format::by_name(path, v)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e.into()),
    }
}
pub fn writer(dir: &Path) -> Result<lock::DirectoryLock> {
    lock::writer(dir).map_err(|e| {
        if e.kind() == io::ErrorKind::TimedOut {
            "mission directory locked after retries (busy or stale .lock)".into()
        } else {
            "cannot create mission directory".into()
        }
    })
}
pub fn existing(dir: &Path, id: &str) -> Result<PathBuf> {
    let p = dir.join(format!("{id}.mission"));
    if record::id(id).is_none() || !p.is_file() {
        return Err("unknown mission ID".into());
    }
    Ok(p)
}
pub fn worktree(path: &str) -> Result<String> {
    let p = env::current_dir()?.join(path);
    if !p.is_dir() {
        return Err(Error::Plain(format!(
            "worktree directory not found: {}",
            p.display()
        )));
    }
    Ok(p.canonicalize()?.display().to_string())
}
fn classify(
    path: &str,
    tree: &str,
    repo_root: impl FnOnce(&str) -> String,
    lookup: impl FnOnce(&str, &str, &str, bool) -> Option<(&'static str, String)>,
) -> Result<(&'static str, String)> {
    let cwd = env::current_dir()?;
    let p = cwd.join(board_git::expand(path));
    if !p.is_file() {
        return Err(Error::Plain(format!(
            "document file not found: {}",
            p.display()
        )));
    }
    let mut repo = repo_root(&cwd.to_string_lossy());
    if repo.is_empty() {
        repo = cwd.display().to_string()
    }
    let base = if tree.is_empty() {
        String::new()
    } else {
        Path::new(&repo).join(tree).display().to_string()
    };
    let doc = lookup(&p.canonicalize()?.to_string_lossy(), &repo, &base, true)
        .ok_or_else(|| format!("cannot classify document: {}", p.display()))?;
    valid(&doc.1, "--doc")?;
    Ok(doc)
}
fn render(raw: &[u8], edits: &Edits, docs: &Edits) -> Result<Vec<u8>> {
    let mut out = record::edited(raw, edits);
    for (op, path) in docs {
        let (root, doc) = if op == "--doc" {
            classify(
                path,
                &String::from_utf8_lossy(field(&out, "worktree")),
                board_git::repo_root,
                board_git::document,
            )?
        } else {
            ("", path.clone())
        };
        out = record::document(&out, root, &doc);
    }
    Ok(out)
}
/// The bytes a mission file holds on disk: `data` as is, or in the format 2
/// layout (`json`): a record as one JSON object, a log or task file as JSON
/// Lines. `data` is always the old layout, which every reader takes.
pub(crate) fn layout(path: &Path, data: &[u8], json: bool) -> Vec<u8> {
    use crate::convert::{mission_record, tsv_rows};
    match (json, path.extension().and_then(|e| e.to_str())) {
        (true, Some("mission")) => mission_record(data).value,
        (true, Some("log" | "tasks")) => tsv_rows(data).value,
        _ => data.to_vec(),
    }
}
fn on_disk(path: &Path, data: &[u8]) -> Vec<u8> {
    layout(path, data, crate::state_version::writes_new())
}
fn publish(path: &Path, data: &[u8]) -> Result<()> {
    replace(path, &on_disk(path, data), None, None).map_err(|e| match e {
        ReplaceError::TemporaryRecordError(_) => "cannot create temporary record".into(),
        _ => "cannot publish mission record".into(),
    })
}
pub fn allocate(dir: &Path, root: &str) -> Result<String> {
    let prefix = if root.is_empty() {
        "M".into()
    } else {
        format!("{root}-")
    };
    let mut ids = record::Sequence::default();
    for entry in fs::read_dir(dir)? {
        let p = entry?.path();
        let name = p.file_name().unwrap().to_string_lossy();
        let mut consider = |s: &str| {
            if let Some(n) = s.strip_prefix(&prefix).filter(|s| record::positive(s)) {
                ids.reserve(n)
            }
        };
        if let Some(stem) = name
            .strip_suffix(".mission")
            .or_else(|| name.strip_suffix(".log"))
        {
            consider(stem)
        }
        if !root.is_empty() && name.starts_with('M') && name.ends_with(".mission") && p.is_file() {
            if let Some((s, _)) =
                String::from_utf8_lossy(field(&read(&p)?, "title")).split_once(':')
            {
                consider(s)
            }
        }
    }
    Ok(format!("{prefix}{}", ids.successor()))
}
pub fn create(dir: &Path, author: &str, a: &Args, now: &str) -> Result<String> {
    let id = allocate(dir, "")?;
    let mut edits: Edits = [
        ("id", id.as_str()),
        ("title", a.args[0]),
        ("owner", author),
        ("status", "design"),
        ("created", now),
        ("updated", now),
    ]
    .map(|(k, v)| (k.into(), v.into()))
    .into();
    edits.extend_from_slice(&a.edits);
    publish(
        &dir.join(format!("{id}.mission")),
        &render(&[], &edits, &a.docs)?,
    )?;
    Ok(id)
}
pub struct Update<'a> {
    pub author: &'a str,
    pub now: &'a str,
    pub edits: Edits,
    pub docs: Edits,
    pub kind: &'a str,
    pub body: &'a str,
}
impl Update<'_> {
    pub fn save(self, path: &Path) -> Result<(String, String)> {
        self.commit(path, publish)
    }
    fn commit(
        mut self,
        path: &Path,
        write: impl FnOnce(&Path, &[u8]) -> Result<()>,
    ) -> Result<(String, String)> {
        let raw = read(path)?;
        let old = String::from_utf8_lossy(field(&raw, "status")).into_owned();
        if self.kind == "decision" && old == "needs-decision" {
            self.edits = vec![("status".into(), "active".into())]
        }
        self.edits.push(("updated".into(), self.now.into()));
        let data = render(&raw, &self.edits, &self.docs)?;
        let new = String::from_utf8_lossy(field(&data, "status")).into_owned();
        write(path, &data)?;
        let mut log = String::new();
        if !self.kind.is_empty() {
            log.push_str(&format!(
                "{}\t{}\t{}\t{}\n",
                self.now, self.author, self.kind, self.body
            ))
        }
        if old != new && self.kind != "done" {
            log.push_str(&format!(
                "{}\t{}\tstatus\tstatus: {old} -> {new}\n",
                self.now, self.author
            ))
        }
        if !log.is_empty() {
            let log_path = path.with_extension("log");
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log_path)?
                .write_all(&on_disk(&log_path, &record::encode(&log)))?
        }
        Ok((old, new))
    }
}
fn files(dir: &Path, suffix: &str) -> Result<Vec<PathBuf>> {
    if !dir.is_dir() {
        return Ok(vec![]);
    }
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir)? {
        let e = entry?;
        if e.file_name().to_string_lossy().ends_with(suffix) {
            paths.push(e.path())
        }
    }
    paths.sort();
    Ok(paths)
}
pub fn listing(dir: &Path, all: bool, tsv: bool) -> Result<Vec<u8>> {
    let cols = [
        "id", "status", "owner", "title", "branch", "worktree", "created", "updated",
    ];
    let mut rows = vec![];
    for p in files(dir, ".mission")? {
        if !p.is_file() || !p.file_name().unwrap().to_string_lossy().starts_with('M') {
            continue;
        }
        let raw = read(&p)?;
        if !all && field(&raw, "status") == b"done" {
            continue;
        }
        let (a, b) =
            record::id(std::str::from_utf8(field(&raw, "id")).unwrap_or("")).unwrap_or_default();
        let key = (a.len(), a.to_owned(), b.len(), b.to_owned());
        let mut line = cols[..if tsv { 8 } else { 4 }]
            .iter()
            .map(|k| field(&raw, k))
            .collect::<Vec<_>>()
            .join(if tsv { &b"\t"[..] } else { &b"  "[..] });
        line.push(b'\n');
        rows.push((key, line))
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(rows.into_iter().flat_map(|(_, v)| v).collect())
}
pub fn show(path: &Path, count: usize, limit: &str) -> Result<Vec<u8>> {
    let log = read(&path.with_extension("log"))?;
    let tasks = read_tasks(path)?;
    let summary = ["open", "claimed", "done"]
        .map(|state| {
            format!(
                "{} {state}",
                tasks.iter().filter(|t| t.state == state).count()
            )
        })
        .join(", ");
    let mut out = read(path)?;
    out.extend(
        format!(
            "tasks: {summary}\nhelpers {}/{limit}\n",
            record::helpers(&log)
        )
        .as_bytes(),
    );
    let entries: Vec<_> = lines(&log).collect();
    out.extend(entries[entries.len().saturating_sub(count)..].join(&b'\n'));
    if count > 0 && log.ends_with(b"\n") {
        out.push(b'\n')
    }
    Ok(out)
}

/// Dispatch holds this guard independently of the short project write lock.
pub fn send_guard(dir: &Path, mid: &str) -> Result<lock::DirectoryLock> {
    let path = dir.join(format!(".send-{mid}.lock"));
    lock::directory_lock(&path, false).map_err(|_| {
        format!(
            "mission send already in progress ({}); \
             remove a stale lock only after verifying no writer remains",
            path.display()
        )
        .into()
    })
}

#[cfg(test)]
mod tests {
    use super::task_file::transaction;
    use super::*;
    use ta_core::mission::tasks::Live;

    #[test]
    fn mission_files_in_the_new_format_read_as_the_old() {
        let dir = env::temp_dir().join(format!("ta-mission-json-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let old = b"id=M1\ndoc=a.md\nstatus=active\ndoc=b.md\n";
        let log = b"1\tme\tnote\thi\n";
        let files = [
            ("M1.mission", crate::convert::mission_record(old).value),
            ("M1.log", crate::convert::tsv_rows(log).value),
        ];
        for (name, bytes) in &files {
            fs::write(dir.join(name), bytes).unwrap();
        }
        let record = read(&dir.join("M1.mission")).unwrap();
        assert_eq!(record, b"doc=a.md\ndoc=b.md\nid=M1\nstatus=active\n");
        assert_eq!(read(&dir.join("M1.log")).unwrap(), log);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn format_two_mission_files_are_json_and_read_back() {
        let dir = env::temp_dir().join(format!("ta-mission-v2-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let record = b"doc=a.md\ndoc=b.md\nid=M1\n".as_slice();
        let rows = b"1\tme\tnote\thi\n2\tme\tstatus\tx\n".as_slice();
        for (name, data) in [("M1.mission", record), ("M1.log", rows), ("M1.tasks", rows)] {
            let path = dir.join(name);
            let bytes = layout(&path, data, true);
            assert!(bytes.starts_with(b"{") || bytes.starts_with(b"["), "{name}");
            assert_eq!(layout(&path, data, false), data);
            fs::write(&path, bytes).unwrap();
            assert_eq!(read(&path).unwrap(), data, "{name}");
        }
        fs::remove_dir_all(dir).unwrap();
    }
    const INITIAL: &[u8] = b"id=M1\nstatus=needs-decision\nfuture=a=\\b\xff\nupdated=1\n";
    struct Fixture(PathBuf);
    impl Fixture {
        fn new(name: &str) -> Self {
            let root = env::temp_dir().join(format!("ta-mission-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&root); // a killed run's leftover under a reused pid
            fs::create_dir(&root).unwrap();
            fs::write(root.join("M1.mission"), INITIAL).unwrap();
            Self(root)
        }
        fn path(&self) -> PathBuf {
            self.0.join("M1.mission")
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap()
        }
    }
    fn tick() -> Result<String> {
        Ok("2".into())
    }
    fn decision(body: &str) -> Update<'_> {
        Update {
            author: "me",
            now: "2",
            edits: vec![],
            docs: vec![],
            kind: "decision",
            body,
        }
    }
    #[test]
    fn decision_resumes_once() {
        let f = Fixture::new("decision");
        let p = f.path();
        assert_eq!(
            decision("resume").save(&p).unwrap(),
            ("needs-decision".into(), "active".into())
        );
        assert_eq!(
            fs::read(&p).unwrap(),
            b"id=M1\nfuture=a=\\b\xff\nstatus=active\nupdated=2\n"
        );
        decision("again").save(&p).unwrap();
        Update {
            edits: vec![("status".into(), "done".into())],
            kind: "done",
            ..decision("finished")
        }
        .save(&p)
        .unwrap();
        assert_eq!(fs::read(p.with_extension("log")).unwrap(),b"2\tme\tdecision\tresume\n2\tme\tstatus\tstatus: needs-decision -> active\n2\tme\tdecision\tagain\n2\tme\tdone\tfinished\n");
    }
    #[test]
    fn tasks_use_project_lock_and_atomic_publish() {
        let f = Fixture::new("tasks");
        let tasks = f.path().with_extension("tasks");
        let log = f.path().with_extension("log");
        let args = Args {
            command: "add",
            args: vec!["M1", "First"],
            ..Default::default()
        };

        let guard = writer(&f.0).unwrap();
        assert!(
            matches!(change_tasks(&f.0,&args,tick,Live::new),Err(Error::Message(m)) if m.contains("busy or stale"))
        );
        assert!(!tasks.exists());
        drop(guard);
        change_tasks(&f.0, &args, tick, Live::new).unwrap();
        let before = || (fs::read(&tasks).unwrap(), fs::read(&log).unwrap());
        let saved = before();
        let args = Args {
            command: "add",
            args: vec!["M1", "Second"],
            ..Default::default()
        };
        let result = transaction(&f.0, &args, tick, Live::new, |path, _| {
            assert_eq!(path, tasks);
            Err("cannot publish mission tasks".into())
        });
        assert!(
            matches!(result,Err(Error::Message(m)) if m.contains("cannot publish mission tasks"))
        );
        assert_eq!(before(), saved);
        assert!(!f.0.join(".lock").exists());
    }
    #[test]
    fn invalid_import_cannot_publish_a_partial_batch() {
        let f = Fixture::new("import");
        fs::write(
            f.0.join("a.md"),
            "# A: First\n- Depends on: nothing\n- Size: S\n",
        )
        .unwrap();
        fs::write(f.0.join("b.md"), "# B: Missing size\n- Depends on: A\n").unwrap();
        let args = Args {
            command: "import",
            args: vec!["M1", f.0.to_str().unwrap()],
            ..Default::default()
        };
        assert!(
            matches!(change_tasks(&f.0,&args,tick,Live::new),Err(Error::Message(m)) if m.contains("invalid or duplicate"))
        );
        assert!(!f.path().with_extension("tasks").exists());
        assert!(!f.path().with_extension("log").exists());
    }
    #[test]
    fn foreign_lock_and_cleanup() {
        let f = Fixture::new("foreign");
        let p = f.path();
        let lock = f.0.join(".lock");
        fs::create_dir(&lock).unwrap();
        assert!(matches!(writer(&f.0),Err(Error::Message(m)) if m.contains("busy or stale")));
        assert!(lock.is_dir());
        fs::remove_dir(&lock).unwrap();
        {
            let _guard = writer(&f.0).unwrap();
            assert!(lock.is_dir());
            assert!(
                matches!(decision("lost").commit(&p,|_,_|Err("cannot publish mission record".into())),Err(Error::Message(m)) if m.contains("publish"))
            );
        }
        assert_eq!(fs::read(p).unwrap(), INITIAL);
        assert_eq!(fs::read_dir(&f.0).unwrap().count(), 1);
    }
    #[test]
    fn temporary_record_failure() {
        let f = Fixture::new("temp");
        assert!(
            matches!(publish(&f.0.join("missing/M1.mission"),b"id=M1\n"),Err(Error::Message(m)) if m=="cannot create temporary record")
        );
    }
    #[test]
    fn unclassified_document_is_rejected() {
        let f = Fixture::new("classify");
        assert!(
            matches!(classify(f.path().to_str().unwrap(),"",|_|f.0.display().to_string(),|_,_,_,_|None),Err(Error::Message(m)) if m.contains("cannot classify document"))
        );
    }
    #[test]
    fn nested_send_does_not_release_foreign_guard() {
        let f = Fixture::new("send");
        let p = f.0.join(".send-M1.lock");
        let guard = send_guard(&f.0, "M1").unwrap();
        assert!(
            matches!(send_guard(&f.0,"M1"),Err(Error::Message(m)) if m.contains("already in progress"))
        );
        assert!(p.is_dir());
        assert!(!f.0.join(".lock").exists());
        drop(guard);
        assert!(!p.exists());
    }
}
