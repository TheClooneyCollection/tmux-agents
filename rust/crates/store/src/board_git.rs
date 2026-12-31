//! Bounded local Git reads and document paths shared by board and mission.
mod paths;
mod process;
mod record;

pub use paths::{document, expand, realpath};
pub use process::bounded;
pub use record::{Commit, Doc, History};

use crate::atomic;
use record::cached;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    path::Path,
    sync::{Mutex, OnceLock},
};
use ta_core::json::{self, Value};

const FORMAT: &str = "--format=COMMIT%x09%H%x09%ct%x09%s";

pub type Run = dyn Fn(&str, &[&str], Option<&[u8]>) -> Option<String> + Send + Sync;
type Key = (String, Vec<String>, Option<Vec<u8>>);

/// Memoised Git reads, like the Python module's process-wide `lru_cache`.
pub struct Reader {
    memo: Mutex<HashMap<Key, Option<String>>>,
    run: Box<Run>,
}

impl Default for Reader {
    fn default() -> Self {
        Self::new(Box::new(process::run))
    }
}

impl Reader {
    pub fn new(run: Box<Run>) -> Self {
        Self {
            memo: Mutex::default(),
            run,
        }
    }

    pub fn read(&self, repo: &str, args: &[&str], stdin: Option<&[u8]>) -> Option<String> {
        let key = (
            repo.to_owned(),
            args.iter().map(|a| a.to_string()).collect(),
            stdin.map(<[u8]>::to_vec),
        );
        if let Some(hit) = self.memo.lock().unwrap().get(&key) {
            return hit.clone();
        }
        let value = (self.run)(repo, args, stdin);
        self.memo.lock().unwrap().insert(key, value.clone());
        value
    }

    pub fn repo_root(&self, path: &str) -> String {
        match self.read(path, &["rev-parse", "--git-common-dir"], None) {
            Some(common) if !common.is_empty() => {
                let resolved = realpath(&Path::new(path).join(common));
                let parent = resolved.parent().unwrap_or(&resolved);
                parent.to_string_lossy().into_owned()
            }
            _ => String::new(),
        }
    }

    fn revision(&self, repo: &str, reference: &str) -> String {
        let spec = format!("{reference}^{{commit}}");
        let args = ["rev-parse", "--verify", "--end-of-options", &spec];
        let sha = self.read(repo, &args, None).unwrap_or_default();
        if is_sha(&sha) {
            sha
        } else {
            String::new()
        }
    }

    pub fn history(
        &self,
        repo: &str,
        branch: &str,
        texts: &[String],
        state: &Path,
        slot: &str,
    ) -> History {
        let head = self.revision(repo, if branch.is_empty() { "HEAD" } else { branch });
        if head.is_empty() {
            return History::default();
        }
        let base = self.base(repo);
        let mentions = mentions(texts);

        let mut parts = vec![repo, branch, &head, &base];
        parts.extend(mentions.iter().map(String::as_str));
        let key = digest(&parts);
        let path = state
            .join("board-git")
            .join(digest(&["slot", slot]) + ".json");
        if let Some(hit) = cached(&path, &key) {
            return hit;
        }

        let mut out = Builder::default();
        if !branch.is_empty() && !base.is_empty() && base != head {
            let range = format!("{base}..{head}");
            let args = [
                "-c",
                "core.quotePath=false",
                "log",
                "-50",
                FORMAT,
                "--name-only",
                &range,
                "--",
            ];
            out.parse(self.read(repo, &args, None).as_deref(), true);
        }
        if !mentions.is_empty() && out.keys.len() < 50 {
            self.mentioned(repo, &mentions, &mut out);
        }
        store(&path, key, &out.history);
        out.history
    }

    /// The base branch commit: `chain.baseBranch` or `main`, local first,
    /// then `origin`.
    fn base(&self, repo: &str) -> String {
        let top = self.read(repo, &["rev-parse", "--show-toplevel"], None);
        let top = top.filter(|t| !t.is_empty()).unwrap_or_else(|| "/".into());
        let config = Path::new(&top).join(".tmux-agents.conf");
        let name = if config.is_file() {
            let file = config.to_string_lossy();
            let args = ["config", "--file", &file, "--get", "chain.baseBranch"];
            self.read(repo, &args, None)
        } else {
            None
        };
        let name = name
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "main".into());
        let reference = format!("refs/heads/{name}");
        let mut base = String::new();
        let normal = ["check-ref-format", "--normalize", &reference];
        if self.read(repo, &normal, None).as_deref() == Some(&reference) {
            base = self.revision(repo, &reference);
            if base.is_empty() {
                base = self.revision(repo, &format!("refs/remotes/origin/{name}"));
            }
        }
        base
    }

    /// The commits the texts mention, in one batch when it can be read.
    fn mentioned(&self, repo: &str, mentions: &[String], out: &mut Builder) {
        let request: String = mentions
            .iter()
            .map(|m| format!("{m}^{{commit}}\n"))
            .collect();
        let check = "--batch-check=%(objectname) %(objecttype)";
        let resolved = self.read(repo, &["cat-file", check], Some(request.as_bytes()));
        let output = resolved.and_then(|resolved| {
            let refs: Vec<&str> = resolved
                .split('\n')
                .filter_map(|line| line.strip_suffix(" commit").filter(|s| is_sha(s)))
                .collect();
            if refs.is_empty() {
                return Some(String::new());
            }
            let mut args = vec!["show", "-s", FORMAT];
            args.extend(refs);
            args.push("--");
            self.read(repo, &args, None)
        });
        match output {
            Some(output) => out.parse(Some(&output), false),
            // One oversized object must not suppress its neighbours.
            None => {
                for mention in mentions {
                    if out.keys.len() == 50 {
                        break;
                    }
                    let spec = format!("{mention}^{{commit}}");
                    let args = ["show", "-s", FORMAT, &spec, "--"];
                    out.parse(self.read(repo, &args, None).as_deref(), false);
                }
            }
        }
    }
}

/// Write the cache record; a failure only costs the next read.
fn store(path: &Path, key: String, history: &History) {
    let record = Value::Object(vec![
        ("key".into(), Value::String(key)),
        ("data".into(), history.to_json()),
    ]);
    if let Some(parent) = path.parent() {
        if fs::create_dir_all(parent).is_ok() {
            let text = json::dumps(&record, json::Style::Default);
            let _ = replace(path, text.as_bytes());
        }
    }
}

fn global() -> &'static Reader {
    static READER: OnceLock<Reader> = OnceLock::new();
    READER.get_or_init(Reader::default)
}

pub fn read(repo: &str, args: &[&str], stdin: Option<&[u8]>) -> Option<String> {
    global().read(repo, args, stdin)
}

pub fn repo_root(path: &str) -> String {
    global().repo_root(path)
}

pub fn history(repo: &str, branch: &str, texts: &[String], state: &Path, slot: &str) -> History {
    global().history(repo, branch, texts, state, slot)
}

fn hex(value: &str) -> bool {
    value
        .bytes()
        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_sha(value: &str) -> bool {
    (40..=64).contains(&value.len()) && hex(value)
}

/// `\b[0-9a-f]{7,40}\b` (ASCII) over the newest texts first, first sighting kept, at most 20.
fn mentions(texts: &[String]) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for text in texts.iter().rev() {
        for word in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
            if (7..=40).contains(&word.len()) && hex(word) && !seen.iter().any(|m| m == word) {
                seen.push(word.to_owned());
                if seen.len() == 20 {
                    return seen;
                }
            }
        }
    }
    seen
}

/// Commits keyed by full SHA and documents keyed by path, in first-seen order.
#[derive(Default)]
struct Builder {
    history: History,
    keys: Vec<String>,
}

impl Builder {
    fn parse(&mut self, raw: Option<&str>, files: bool) {
        for line in raw.unwrap_or_default().split('\n') {
            let item = line.strip_prefix("COMMIT\t").and_then(|rest| {
                let (sha, rest) = rest.split_once('\t')?;
                let (time, subject) = rest.split_once('\t')?;
                let digits = !time.is_empty() && time.bytes().all(|b| b.is_ascii_digit());
                (!sha.is_empty() && hex(sha) && digits).then_some((sha, time, subject))
            });
            match item {
                Some((sha, time, subject)) if self.keys.len() < 50 => {
                    if !self.keys.iter().any(|k| k == sha) {
                        self.keys.push(sha.to_owned());
                        self.history.commits.push(Commit {
                            sha: sha[..sha.len().min(7)].to_owned(),
                            subject: subject.to_owned(),
                            time: time.parse().unwrap_or(u64::MAX),
                        });
                    }
                }
                _ if files
                    && self.history.docs.len() < 100
                    && is_doc(line)
                    && !self.history.docs.iter().any(|d| d.path == line) =>
                {
                    let path = line.to_owned();
                    self.history.docs.push(Doc { path });
                }
                _ => {}
            }
        }
    }
}

/// `(CHANGELOG|docs/.*)\.md`
fn is_doc(line: &str) -> bool {
    line.strip_suffix(".md")
        .is_some_and(|stem| stem == "CHANGELOG" || stem.starts_with("docs/"))
}

/// tmux_agents_core.replace: a private 0600 staging file renamed over the record.
fn replace(path: &Path, data: &[u8]) -> Result<(), atomic::ReplaceError> {
    atomic::replace(path, data, None, None)
}

pub fn digest(parts: &[&str]) -> String {
    let hash = Sha256::digest(parts.join("\0").as_bytes());
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    //! The cases of tests/helpers/board-git.py, one board snapshot per fresh Reader.
    use super::paths::{document_in, expand_with};
    use super::process::{run, LIMIT};
    use super::*;
    use std::{
        env,
        io::Write,
        path::PathBuf,
        process::{Command, Stdio},
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };

    fn git(repo: &Path, args: &[&str], input: Option<&str>) -> String {
        let mut child = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(input.unwrap_or("").as_bytes()).unwrap();
        drop(stdin);
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("ta-board-git-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(dir).unwrap()
    }

    struct Fixture {
        dir: PathBuf,
        repo: PathBuf,
        state: PathBuf,
        base: String,
        tree: String,
        refs: Vec<String>,
        first: String,
        last: String,
        blob: String,
        tag: String,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let dir = scratch(name);
            let repo = dir.join("git-budget");
            fs::create_dir(&repo).unwrap();
            let g = |args: &[&str]| git(&repo, args, None);
            g(&["init", "-q", "-b", "main"]);
            g(&["config", "user.name", "Test"]);
            g(&["config", "user.email", "test@example.com"]);
            g(&["config", "commit.gpgsign", "false"]);
            g(&["commit", "-qm", "Base", "--allow-empty"]);
            let base = g(&["rev-parse", "HEAD"]);
            let tree = g(&["rev-parse", "HEAD^{tree}"]);
            let refs: Vec<String> = (0..25)
                .map(|n| {
                    g(&[
                        "commit-tree",
                        &tree,
                        "-p",
                        &base,
                        "-m",
                        &format!("Mention {n}"),
                    ])
                })
                .collect();
            g(&["checkout", "-qb", "topic"]);
            // Branch commits come first, with their documentation kept independently.
            fs::create_dir(repo.join("docs")).unwrap();
            for n in 0..105 {
                fs::write(repo.join(format!("docs/{n:03}.md")), "Documentation\n").unwrap();
            }
            g(&["add", "docs"]);
            g(&["commit", "-qm", "Branch docs"]);
            let first = g(&["rev-parse", "HEAD"]);
            g(&["commit", "-qm", "Branch latest", "--allow-empty"]);
            let last = g(&["rev-parse", "HEAD"]);
            let blob = g(&["rev-parse", "HEAD:docs/000.md"]);
            g(&[
                "tag",
                "-a",
                "mentioned-tag",
                &refs[7],
                "-m",
                "Annotated tag",
            ]);
            let tag = g(&["rev-parse", "mentioned-tag"]);
            let state = dir.join("state/tmux-agents");
            Self {
                dir,
                repo,
                state,
                base,
                tree,
                refs,
                first,
                last,
                blob,
                tag,
            }
        }

        fn commits(&self, shas: &[&str]) -> Vec<Commit> {
            let show =
                |format: &str, sha: &str| git(&self.repo, &["show", "-s", format, sha], None);
            shas.iter()
                .map(|sha| Commit {
                    sha: sha[..7].to_owned(),
                    subject: show("--format=%s", sha),
                    time: show("--format=%ct", sha).parse().unwrap(),
                })
                .collect()
        }

        fn branch(&self) -> Vec<&str> {
            vec![&self.last, &self.first]
        }

        fn cache_files(&self) -> usize {
            fs::read_dir(self.state.join("board-git"))
                .unwrap()
                .filter(|e| e.as_ref().unwrap().path().extension() == Some("json".as_ref()))
                .count()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[derive(Clone)]
    struct Mission {
        id: &'static str,
        branch: &'static str,
        texts: Vec<String>,
        worktree: PathBuf,
    }

    fn mission(f: &Fixture, id: &'static str, branch: &'static str, texts: &[&str]) -> Mission {
        Mission {
            id,
            branch,
            texts: texts.iter().map(|t| t.to_string()).collect(),
            worktree: f.repo.clone(),
        }
    }

    /// Like the board-data.sh git stub, `fail` = (command, `exit` or `timeout`) fails
    /// only the batch stage: per-ref fallbacks keep `^{commit}`. Each snapshot is a
    /// new board process. Returns the metadata process count.
    fn snapshot(
        f: &Fixture,
        missions: &[Mission],
        fail: Option<(&'static str, &'static str)>,
    ) -> (HashMap<&'static str, History>, usize) {
        let calls = Arc::new(Mutex::new(0));
        let seen = calls.clone();
        let reader = Reader::new(Box::new(move |repo, args, stdin| {
            let command = args
                .iter()
                .find(|a| ["show", "log", "cat-file"].contains(a));
            if let Some(command) = command {
                *seen.lock().unwrap() += 1;
                let batch = !args.iter().any(|a| a.contains("^{commit}"));
                match fail {
                    Some((c, "exit")) if c == *command && batch => return None,
                    Some((c, _)) if c == *command && batch => {
                        let mut sleep = Command::new("/bin/sh");
                        sleep.args(["-c", "exec sleep 30"]);
                        let timeout = Duration::from_millis(100);
                        return bounded(sleep, b"", timeout).map(|_| String::new());
                    }
                    _ => {}
                }
            }
            run(repo, args, stdin)
        }));
        let data = missions
            .iter()
            .map(|m| {
                let repo = m.worktree.to_str().unwrap();
                let h = reader.history(repo, m.branch, &m.texts, &f.state, m.id);
                (m.id, h)
            })
            .collect();
        let count = *calls.lock().unwrap();
        (data, count)
    }

    fn set(missions: &mut Vec<Mission>, m: Mission) {
        missions.retain(|old| old.id != m.id);
        missions.push(m);
    }

    fn base_missions(f: &Fixture) -> Vec<Mission> {
        let r = &f.refs;
        let mentions = format!(
            "{} deadbee {} {} {} {} {} {}",
            r[3],
            &r[1][..7],
            &r[3][..7],
            &f.blob[..7],
            f.tag,
            "0".repeat(40),
            r[5]
        );
        let rotated: Vec<&str> = r[8..].iter().chain(&r[..8]).map(String::as_str).collect();
        vec![
            mission(f, "M1", "topic", &[&r[0], &mentions]),
            // Distinct missions deliberately share the same repo and branch.
            mission(f, "M2", "topic", &[&rotated.join(" ")]),
            // An empty branch suppresses branch history even when HEAD resolves identically.
            mission(f, "M3", "", &[&r[0], &mentions]),
        ]
    }

    #[test]
    fn ordered_mentions_caps_and_independent_caches() {
        let f = Fixture::new("mentions");
        let r = &f.refs;
        let mut missions = base_missions(&f);
        let mut one = f.branch();
        one.extend([&r[3], &r[1], &r[7], &r[5], &r[0]].map(String::as_str));
        let mut two = f.branch();
        two.extend(r[8..].iter().chain(&r[..3]).map(String::as_str));
        let (data, cold) = snapshot(&f, &missions, None);
        assert_eq!(data["M1"].commits, f.commits(&one), "ordered mentions");
        assert_eq!(data["M2"].commits, f.commits(&two), "20 mention cap");
        assert_eq!(data["M3"].commits, f.commits(&one[2..]), "empty branch");
        let docs: Vec<String> = (0..100).map(|n| format!("docs/{n:03}.md")).collect();
        let paths: Vec<&String> = data["M1"].docs.iter().map(|d| &d.path).collect();
        assert_eq!(
            paths,
            docs.iter().collect::<Vec<_>>(),
            "document order or cap"
        );
        assert!(
            data["M3"].docs.is_empty(),
            "empty branch acquired documents"
        );
        assert!(cold <= 7, "cold metadata process budget: {cold} > 7");
        let (warm_data, warm) = snapshot(&f, &missions, None);
        assert_eq!(data, warm_data, "warm differs from cold");
        assert_eq!(warm, 0, "same repo/branch missions evict each other");
        // A log edit invalidates only that mission; then all three are warm again.
        set(&mut missions, mission(&f, "M1", "topic", &[&r[10]]));
        missions.sort_by_key(|m| m.id);
        let (changed, edit) = snapshot(&f, &missions, None);
        let mut edited = f.branch();
        edited.push(&r[10]);
        assert_eq!(changed["M1"].commits, f.commits(&edited), "stale log cache");
        assert_eq!((&changed["M2"], &changed["M3"]), (&data["M2"], &data["M3"]));
        assert!(edit <= 3, "log edit rebuilt unrelated missions: {edit}");
        assert_eq!(
            snapshot(&f, &missions, None).1,
            0,
            "cache misses after edit"
        );
    }

    #[test]
    fn invalid_mentions_stay_empty_and_cached() {
        let f = Fixture::new("invalid");
        let texts = format!("deadbee {}", f.blob);
        let missions = [mission(&f, "M4", "", &[&texts])];
        let (invalid, calls) = snapshot(&f, &missions, None);
        assert_eq!(invalid["M4"].commits, [], "invalid refs selected HEAD");
        assert!(
            calls <= 1,
            "invalid refs exceeded one metadata process: {calls}"
        );
        assert_eq!(
            snapshot(&f, &missions, None).1,
            0,
            "empty result not cached"
        );
    }

    #[test]
    fn revisit_reads_objects_that_arrived_and_rotation_keeps_one_slot() {
        let f = Fixture::new("arrived");
        let raw = format!(
            "tree {}\nparent {}\nauthor Test <test@example.com> 1234567890 +0000\n\
             committer Test <test@example.com> 1234567890 +0000\n\nArrived later\n",
            f.tree, f.base
        );
        let hash = |write: bool| {
            let mut args = vec!["hash-object", "-t", "commit", "--stdin"];
            if write {
                args.insert(1, "-w");
            }
            git(&f.repo, &args, Some(&raw))
        };
        let later = hash(false);
        let mut missions = base_missions(&f);
        set(&mut missions, mission(&f, "M5", "", &[&later]));
        let (absent, _) = snapshot(&f, &missions, None);
        assert_eq!(absent["M5"].commits, [], "unwritten object exists");
        set(&mut missions, mission(&f, "M5", "", &[&f.refs[0]]));
        snapshot(&f, &missions, None);
        assert_eq!(hash(true), later);
        set(&mut missions, mission(&f, "M5", "", &[&later]));
        let (arrived, _) = snapshot(&f, &missions, None);
        assert_eq!(
            arrived["M5"].commits,
            f.commits(&[&later]),
            "old empty cache"
        );
        // Rotating one mission does not leave one permanent file for each input.
        let before = f.cache_files();
        for reference in &f.refs[..12] {
            set(&mut missions, mission(&f, "M5", "", &[reference]));
            let (rotated, _) = snapshot(&f, &missions, None);
            assert_eq!(
                rotated["M5"].commits,
                f.commits(&[reference]),
                "stale rotation"
            );
        }
        assert_eq!(f.cache_files(), before, "cache grows for historical inputs");
    }

    #[test]
    fn branch_and_worktree_changes_refresh_the_same_slot() {
        let f = Fixture::new("moves");
        let mut missions = base_missions(&f);
        let (data, _) = snapshot(&f, &missions, None);
        set(&mut missions, mission(&f, "M5", "", &[&f.refs[0]]));
        snapshot(&f, &missions, None);
        let before = f.cache_files();
        let linked = f.dir.join("git-budget-linked");
        let linked_arg = linked.to_str().unwrap();
        git(
            &f.repo,
            &["worktree", "add", "-q", "--detach", linked_arg, "topic"],
            None,
        );
        for n in 0..12 {
            let branch = ["topic", "", "main"][n % 3];
            let mut m = mission(&f, "M5", branch, &[&f.refs[n]]);
            if n % 2 == 1 {
                m.worktree = linked.clone();
            }
            set(&mut missions, m);
            let (moved, _) = snapshot(&f, &missions, None);
            let mut expected = if branch == "topic" {
                f.branch()
            } else {
                vec![]
            };
            expected.push(&f.refs[n]);
            assert_eq!(
                moved["M5"].commits,
                f.commits(&expected),
                "stale slot at {n}"
            );
            assert_eq!((&moved["M2"], &moved["M3"]), (&data["M2"], &data["M3"]));
        }
        assert_eq!(
            f.cache_files(),
            before,
            "cache grows for branch/worktree changes"
        );
        assert_eq!(
            snapshot(&f, &missions, None).1,
            0,
            "rotation left no warm cache"
        );
        assert_eq!(repo_root(linked_arg), f.repo.to_str().unwrap());
        assert_eq!(repo_root(f.dir.to_str().unwrap()), "");
    }

    #[test]
    fn output_limits_isolate_huge_subjects() {
        let f = Fixture::new("limits");
        let r = &f.refs;
        let commit = |message: String| {
            let args = ["commit-tree", &f.tree, "-p", &f.base];
            git(&f.repo, &args, Some(&message))
        };
        let huge = commit("H".repeat(LIMIT + 20) + "\n");
        let medium: Vec<String> = ["B", "D"]
            .iter()
            .map(|l| commit(l.repeat(550000) + "\n"))
            .collect();
        let cases = [
            (vec![&r[0], &huge, &r[1]], vec![&r[0], &r[1]]),
            (
                vec![&r[0], &medium[0], &medium[1], &r[1]],
                vec![&r[0], &medium[0], &medium[1], &r[1]],
            ),
        ];
        for (mentioned, expected) in cases {
            let text: Vec<&str> = mentioned.iter().map(|s| s.as_str()).collect();
            let missions = [mission(&f, "M5", "", &[&text.join(" ")])];
            let (limited, processes) = snapshot(&f, &missions, None);
            let expected: Vec<&str> = expected.iter().map(|s| s.as_str()).collect();
            assert_eq!(
                limited["M5"].commits,
                f.commits(&expected),
                "{}",
                text.len()
            );
            assert!(processes <= mentioned.len() + 2, "fallback budget");
        }
    }

    #[test]
    fn failed_batch_stages_fall_back_per_ref() {
        let f = Fixture::new("fallback");
        let stages = [
            ("cat-file", "exit"),
            ("show", "exit"),
            ("cat-file", "timeout"),
            ("show", "timeout"),
        ];
        for (n, stage) in stages.into_iter().enumerate() {
            let command = stage.0;
            let mentioned = [f.refs[n + 2].as_str(), "deadbee", f.refs[n + 10].as_str()];
            let missions = [mission(&f, "M5", "", &[&mentioned.join(" ")])];
            let (recovered, processes) = snapshot(&f, &missions, Some(stage));
            let expected = f.commits(&[mentioned[0], mentioned[2]]);
            assert_eq!(
                recovered["M5"].commits, expected,
                "{command} discarded commits"
            );
            assert!(
                processes <= mentioned.len() + 2,
                "{command} fallback budget"
            );
        }
    }

    #[test]
    fn base_branch_comes_from_project_config() {
        let f = Fixture::new("config");
        fs::write(
            f.repo.join(".tmux-agents.conf"),
            "[chain]\n\tbaseBranch = topic\n",
        )
        .unwrap();
        let missions = [mission(&f, "M1", "topic", &[])];
        let (data, _) = snapshot(&f, &missions, None);
        assert_eq!(
            data["M1"],
            History::default(),
            "branch equal to base has no history"
        );
        let missions = [mission(&f, "M1", "missing", &[&f.refs[0]])];
        assert_eq!(snapshot(&f, &missions, None).0["M1"], History::default());
    }

    #[test]
    fn cache_record_bytes_match_python() {
        let history = History {
            commits: vec![Commit {
                sha: "abc1234".into(),
                subject: "é\"\t".into(),
                time: 12,
            }],
            docs: vec![Doc {
                path: "docs/a.md".into(),
            }],
        };
        let record = Value::Object(vec![
            ("key".into(), Value::String("k".into())),
            ("data".into(), history.to_json()),
        ]);
        let text = json::dumps(&record, json::Style::Default);
        assert_eq!(
            text,
            r#"{"key": "k", "data": {"commits": [{"sha": "abc1234", "subject": "\u00e9\"\t", "time": 12}], "docs": [{"path": "docs/a.md", "source": "branch"}]}}"#
        );
        let dir = scratch("record");
        let path = dir.join("slot.json");
        replace(&path, text.as_bytes()).unwrap();
        assert_eq!(cached(&path, "k"), Some(history));
        assert_eq!(cached(&path, "other"), None);
        fs::write(&path, r#"{"key": "k", "data": []}"#).unwrap();
        assert_eq!(cached(&path, "k"), None);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "staging file left");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn digests_and_mentions() {
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert_eq!(digest(&[""]), empty);
        let slot = "cb7457c3309ab2d7d112b8c4154c3befb3626fb3ae5df637ec845434f5917807";
        assert_eq!(digest(&["slot", "M1"]), slot);
        let long = "a".repeat(41);
        let texts = [
            format!("abc1234_x ABC1234 {long} abc123 0123456é"),
            "fedcba9,abc1234 fedcba9".to_owned(),
        ];
        assert_eq!(mentions(&texts), ["fedcba9", "abc1234", "0123456"]);
        let many: Vec<String> = (0..25).map(|n| format!("{n:07x}")).collect();
        assert_eq!(mentions(&[many.join(" ")]), many[..20]);
    }

    #[test]
    fn bounded_reads() {
        let sh = |script: &str| {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", script]);
            command
        };
        let quick = Duration::from_secs(5);
        assert_eq!(bounded(sh("cat"), b"hi", quick), Some(b"hi".to_vec()));
        assert_eq!(bounded(sh("echo out; exit 3"), b"", quick), None);
        let full = bounded(sh("head -c 1048576 /dev/zero"), b"", quick);
        assert_eq!(full.map(|d| d.len()), Some(LIMIT));
        assert_eq!(bounded(sh("head -c 1048577 /dev/zero"), b"", quick), None);
        assert_eq!(bounded(Command::new("/nonexistent/git"), b"", quick), None);
        let short = Duration::from_millis(100);
        let started = Instant::now();
        assert_eq!(
            bounded(sh("exec sleep 30"), b"", short),
            None,
            "read timeout"
        );
        assert_eq!(
            bounded(sh("exec >&-; exec sleep 30"), b"", short),
            None,
            "exit timeout"
        );
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "child not killed"
        );
        assert_eq!(run("", &["status"], None), None);
    }

    #[test]
    fn document_roots() {
        let dir = scratch("documents");
        let (repo, worktree, home) = (dir.join("repo"), dir.join("wt"), dir.join("home"));
        for path in [
            "repo/docs/a.md",
            "wt/docs/b.md",
            "home/notes/x.md",
            "out.md",
        ] {
            let path = dir.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "doc\n").unwrap();
        }
        std::os::unix::fs::symlink("../home/notes/x.md", repo.join("link.md")).unwrap();
        let s = |p: &Path| p.to_str().unwrap().to_owned();
        let (r, w, h) = (s(&repo), s(&worktree), s(&home));
        let doc = |path: &str, wt: &str, existing: bool, home: Option<&str>| {
            document_in(path, &r, wt, existing, home, &dir)
        };
        let pair = |label: &'static str, path: &str| Some((label, path.to_owned()));
        assert_eq!(doc("docs/a.md", "", false, None), pair("repo", "docs/a.md"));
        assert_eq!(
            doc("docs/b.md", &w, true, None),
            pair("worktree", "docs/b.md")
        );
        assert_eq!(doc("docs/a.md", &w, true, None), pair("repo", "docs/a.md"));
        assert_eq!(doc("docs/none.md", &w, true, None), None);
        assert_eq!(
            doc("docs/none.md", &w, false, None),
            pair("worktree", "docs/none.md")
        );
        assert_eq!(
            doc("../repo/docs/a.md", &w, true, None),
            pair("repo", "docs/a.md")
        );
        assert_eq!(
            doc("~/notes/x.md", "", true, Some(&h)),
            pair("repo", "~/notes/x.md")
        );
        assert_eq!(
            doc("link.md", "", true, Some(&h)),
            pair("repo", "~/notes/x.md")
        );
        let outside = s(&dir.join("out.md"));
        assert_eq!(doc(&outside, "", true, Some(&h)), pair("repo", &outside));
        assert_eq!(
            doc("", "", false, None),
            pair("repo", &r),
            "root is not inside"
        );
        let fallback = document_in("repo/docs/a.md", "", "", true, None, &dir);
        assert_eq!(fallback, pair("repo", "repo/docs/a.md"), "cwd root");
        assert_eq!(expand_with("~/x", None), PathBuf::from("~/x"));
        assert_eq!(expand_with("~", Some("/h")), PathBuf::from("~"));
        assert_eq!(expand_with("~/x", Some("/h")), PathBuf::from("/h/x"));
        let missing = realpath(&dir.join("missing/../repo/./docs//a.md"));
        assert_eq!(missing, repo.join("docs/a.md"));
        fs::remove_dir_all(dir).unwrap();
    }
}
