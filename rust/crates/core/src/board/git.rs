//! Bounded local Git reads and document paths shared by board and mission.
use crate::json::{self, Value};
use std::{
    collections::HashMap,
    env,
    ffi::OsString,
    fs::{self, OpenOptions},
    io::{ErrorKind, Read, Write},
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    path::{Component, Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

const FORMAT: &str = "--format=COMMIT%x09%H%x09%ct%x09%s";
const LIMIT: usize = 1048576;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub subject: String,
    pub time: u64,
}

/// A document the branch changed. Its source is always `branch`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doc {
    pub path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    pub commits: Vec<Commit>,
    pub docs: Vec<Doc>,
}

impl History {
    pub fn to_json(&self) -> Value {
        let s = |v: &str| Value::String(v.to_owned());
        let commits = self.commits.iter().map(|c| {
            Value::Object(vec![
                ("sha".into(), s(&c.sha)),
                ("subject".into(), s(&c.subject)),
                ("time".into(), Value::Number(c.time.to_string())),
            ])
        });
        let docs = self.docs.iter().map(|d| {
            Value::Object(vec![
                ("path".into(), s(&d.path)),
                ("source".into(), s("branch")),
            ])
        });
        Value::Object(vec![
            ("commits".into(), Value::Array(commits.collect())),
            ("docs".into(), Value::Array(docs.collect())),
        ])
    }

    /// A cache record this module did not write counts as a miss.
    fn from_json(value: &Value) -> Option<Self> {
        let mut out = History::default();
        for c in list(field(value, "commits"))? {
            let time = match field(c, "time")? {
                Value::Number(n) => n.parse().ok()?,
                _ => return None,
            };
            let (sha, subject) = (text(field(c, "sha"))?, text(field(c, "subject"))?);
            out.commits.push(Commit { sha, subject, time });
        }
        for d in list(field(value, "docs"))? {
            let path = text(field(d, "path"))?;
            out.docs.push(Doc { path });
        }
        Some(out)
    }
}

/// Python dicts keep the last duplicate key.
fn field<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    match value {
        Value::Object(f) => f.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v),
        _ => None,
    }
}

fn text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(s) => Some(s.clone()),
        _ => None,
    }
}

fn list(value: Option<&Value>) -> Option<&Vec<Value>> {
    match value? {
        Value::Array(items) => Some(items),
        _ => None,
    }
}

pub type Run = dyn Fn(&str, &[&str], Option<&[u8]>) -> Option<String> + Send + Sync;
type Key = (String, Vec<String>, Option<Vec<u8>>);

/// Memoised Git reads, like the Python module's process-wide `lru_cache`.
pub struct Reader {
    memo: Mutex<HashMap<Key, Option<String>>>,
    run: Box<Run>,
}

impl Default for Reader {
    fn default() -> Self {
        Self::new(Box::new(run))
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
                    for mention in &mentions {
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
        let record = Value::Object(vec![
            ("key".into(), Value::String(key)),
            ("data".into(), out.history.to_json()),
        ]);
        if let Some(parent) = path.parent() {
            if fs::create_dir_all(parent).is_ok() {
                let text = json::dumps(&record, json::Style::Default);
                let _ = replace(&path, text.as_bytes());
            }
        }
        out.history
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
                _ if files && self.history.docs.len() < 100 && is_doc(line) => {
                    if !self.history.docs.iter().any(|d| d.path == line) {
                        let path = line.to_owned();
                        self.history.docs.push(Doc { path });
                    }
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

fn cached(path: &Path, key: &str) -> Option<History> {
    let text = String::from_utf8(fs::read(path).ok()?).ok()?;
    let record = json::parse(&text)?;
    match field(&record, "key")? {
        Value::String(k) if k == key => History::from_json(field(&record, "data")?),
        _ => None,
    }
}

/// tmux_agents_core.replace: a private staging file renamed over the record.
fn replace(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut random = [0; 8];
    fs::File::open("/dev/urandom")?.read_exact(&mut random)?;
    let mut name = OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".{:016x}", u64::from_be_bytes(random)));
    let stage = path.with_file_name(name);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&stage)?;
    let result = file.write_all(data);
    drop(file);
    let result = result.and_then(|()| fs::rename(&stage, path));
    let _ = fs::remove_file(&stage);
    result
}

fn run(repo: &str, args: &[&str], stdin: Option<&[u8]>) -> Option<String> {
    if repo.is_empty() || !Path::new(repo).is_dir() {
        return None;
    }
    let mut command = Command::new("git");
    command
        .args(["--no-pager", "-C", repo])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0");
    let data = bounded(command, stdin.unwrap_or_default(), Duration::from_secs(2))?;
    let text = String::from_utf8_lossy(&data).into_owned();
    Some(match text.strip_suffix('\n') {
        Some(stripped) => stripped.to_owned(),
        None => text,
    })
}

/// Run to a zero exit within `timeout`, reading stdout while it stays within 1 MiB.
/// A spawn or read failure, timeout, oversized output or nonzero exit gives `None`.
pub fn bounded(mut command: Command, stdin: &[u8], timeout: Duration) -> Option<Vec<u8>> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + timeout;
    let result = collect(&mut child, stdin, deadline);
    if !matches!(child.try_wait(), Ok(Some(_))) {
        let _ = child.kill();
    }
    let _ = child.wait();
    result
}

fn collect(child: &mut Child, stdin: &[u8], deadline: Instant) -> Option<Vec<u8>> {
    let mut input = child.stdin.take()?;
    input.write_all(stdin).ok()?;
    drop(input);
    let mut stdout = child.stdout.take()?;
    let mut data = Vec::new();
    let mut chunk = [0; 8192];
    while data.len() <= LIMIT {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() || !readable(stdout.as_raw_fd(), remaining)? {
            return None;
        }
        match stdout.read(&mut chunk) {
            Ok(0) => return wait(child, deadline)?.then_some(data),
            Ok(n) => data.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    None
}

/// Some(false) on timeout, None on a poll error.
fn readable(fd: i32, remaining: Duration) -> Option<bool> {
    let ms = remaining.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32;
    let mut poll = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        // SAFETY: one valid pollfd for the duration of the call.
        match unsafe { libc::poll(&mut poll, 1, ms) } {
            0 => return Some(false),
            n if n > 0 => return Some(true),
            _ if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted => {}
            _ => return None,
        }
    }
}

/// Popen.wait(timeout): whether it exited zero, or None once the deadline passes.
fn wait(child: &mut Child, deadline: Instant) -> Option<bool> {
    let mut delay = Duration::from_micros(500);
    loop {
        if let Some(status) = child.try_wait().ok()? {
            return Some(status.success());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return None;
        }
        thread::sleep(delay.min(remaining));
        delay = (delay * 2).min(Duration::from_millis(50));
    }
}

/// os.path.realpath without strict mode: missing components stay as written.
pub fn realpath(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir().unwrap_or_default().join(path)
    };
    let mut pending = Vec::new();
    push_components(&mut pending, &absolute);
    let mut resolved = PathBuf::from("/");
    let mut links = 0;
    while let Some(name) = pending.pop() {
        if name == ".." {
            resolved.pop();
            continue;
        }
        let candidate = resolved.join(&name);
        match fs::read_link(&candidate) {
            Ok(target) if links < 40 => {
                links += 1;
                if target.is_absolute() {
                    resolved = PathBuf::from("/");
                }
                push_components(&mut pending, &target);
            }
            // A symlink loop is returned unresolved from here on.
            Ok(_) => return pending.iter().rev().fold(candidate, |p, n| p.join(n)),
            Err(_) => resolved = candidate,
        }
    }
    resolved
}

/// Push in reverse so the next component pops first.
fn push_components(pending: &mut Vec<OsString>, path: &Path) {
    let parts: Vec<OsString> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_owned()),
            Component::ParentDir => Some("..".into()),
            _ => None,
        })
        .collect();
    pending.extend(parts.into_iter().rev());
}

fn home() -> Option<String> {
    env::var("HOME").ok().filter(|h| !h.is_empty())
}

pub fn expand(path: &str) -> PathBuf {
    expand_with(path, home().as_deref())
}

fn expand_with(path: &str, home: Option<&str>) -> PathBuf {
    match (path.strip_prefix('~'), home) {
        (Some(rest), Some(home)) if rest.starts_with('/') => PathBuf::from(format!("{home}{rest}")),
        _ => PathBuf::from(path),
    }
}

/// Classify a document as (`worktree` or `repo`, display path).
pub fn document(
    path: &str,
    repo: &str,
    worktree: &str,
    existing: bool,
) -> Option<(&'static str, String)> {
    let cwd = env::current_dir().unwrap_or_default();
    document_in(path, repo, worktree, existing, home().as_deref(), &cwd)
}

fn document_in(
    path: &str,
    repo: &str,
    worktree: &str,
    existing: bool,
    home: Option<&str>,
    cwd: &Path,
) -> Option<(&'static str, String)> {
    let mut roots: Vec<(&'static str, PathBuf)> = [("worktree", worktree), ("repo", repo)]
        .into_iter()
        .filter(|(_, base)| !base.is_empty())
        .map(|(label, base)| (label, PathBuf::from(base)))
        .collect();
    if roots.is_empty() {
        roots.push(("repo", cwd.to_path_buf()));
    }
    // Strictly inside: the root itself is not one of its own parents.
    let inside = |resolved: &Path, root: &Path| {
        let rest = resolved.strip_prefix(realpath(root)).ok()?;
        (!rest.as_os_str().is_empty()).then(|| rest.to_string_lossy().into_owned())
    };
    for (_, base) in &roots {
        let absolute = base.join(expand_with(path, home));
        if existing && !absolute.is_file() {
            continue;
        }
        let resolved = realpath(&absolute);
        for (label, root) in &roots {
            if let Some(rest) = inside(&resolved, root) {
                return Some((label, rest));
            }
        }
        if let Some(rest) = home.and_then(|home| inside(&resolved, Path::new(home))) {
            return Some(("repo", format!("~/{rest}")));
        }
        return Some(("repo", resolved.to_string_lossy().into_owned()));
    }
    None
}

pub fn digest(parts: &[&str]) -> String {
    let hash = sha256(parts.join("\0").as_bytes());
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in message.chunks(64) {
        let mut w = [0u32; 64];
        for (i, word) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes(word.try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [
                t1.wrapping_add(t2),
                v[0],
                v[1],
                v[2],
                v[3].wrapping_add(t1),
                v[4],
                v[5],
                v[6],
            ];
        }
        for (a, b) in h.iter_mut().zip(v) {
            *a = a.wrapping_add(b);
        }
    }
    let mut out = [0; 32];
    for (chunk, word) in out.chunks_mut(4).zip(h) {
        chunk.copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    //! The cases of tests/helpers/board-git.py, one board snapshot per fresh Reader.
    use super::*;
    use std::sync::{Arc, Mutex};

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
