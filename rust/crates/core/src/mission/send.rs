//! `mission send`: reuse or replace the interface, or start a sub-mission at
//! the helper limit. Everything outside the arguments goes through `Io`.
use super::{
    cli::Result,
    record::{self, decode, field, lines, Edits},
};
use std::path::{Path, PathBuf};

pub trait Io {
    type Guard;
    /// The project `.lock`.
    fn writer(&mut self) -> Result<Self::Guard>;
    /// `.send-ID.lock`, never waited for.
    fn send_guard(&mut self, mid: &str) -> Result<Self::Guard>;
    fn existing(&mut self, mid: &str) -> Result<PathBuf>;
    fn is_file(&mut self, path: &Path) -> bool;
    fn read(&mut self, path: &Path) -> Result<Vec<u8>>;
    /// `project_base_branch`.
    fn base(&mut self) -> Result<String>;
    /// `mission_root`.
    fn repo(&mut self) -> Result<String>;
    fn limit(&mut self) -> String;
    /// Whether `owner` names a live pane whose role is interface.
    fn live(&mut self, owner: &str) -> Result<bool>;
    /// The commit `branch` points at.
    fn tip(&mut self, branch: &str) -> Option<String>;
    fn now(&mut self) -> Result<String>;
    fn allocate(&mut self, root: &str) -> Result<String>;
    /// Publish a new record from `edits`, then add each of `docs` as `--doc`.
    fn create(&mut self, path: &Path, edits: &Edits, docs: &[String]) -> Result<()>;
    /// `update(path, author, edits, kind=kind, body=body)`.
    fn update(&mut self, p: &Path, by: &str, e: Edits, kind: &str, body: &str) -> Result<()>;
    /// Run a child command with its stdout on stderr; false when it fails.
    fn run(&mut self, args: &[&str]) -> Result<bool>;
    fn print(&mut self, line: &str) -> Result<()>;
}

/// The text argument, or stdin when it is omitted or `-`.
pub fn text(
    arg: Option<&str>,
    terminal: impl FnOnce() -> bool,
    stdin: impl FnOnce() -> Result<String>,
) -> Result<String> {
    let text = match arg {
        Some(t) if t != "-" => t.to_owned(),
        _ if terminal() => return Err("send needs text as an argument or on stdin".into()),
        _ => stdin()?,
    };
    if text.is_empty() {
        return Err("send text must not be empty".into());
    }
    Ok(text)
}

/// Python's `str.isspace`.
fn space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\x1c'..='\x1f')
}
/// First non-blank line, whitespace runs collapsed, at most 60 characters.
pub fn title(body: &str) -> String {
    let text = String::from_utf8_lossy(&record::encode(body)).into_owned();
    let Some(line) = text.split('\n').find(|l| l.chars().any(|c| !space(c))) else {
        return "Follow-up task".into();
    };
    let words: Vec<_> = line.split(space).filter(|w| !w.is_empty()).collect();
    words.join(" ").chars().take(60).collect()
}
fn text_of(raw: &[u8], key: &str) -> String {
    decode(field(raw, key))
}
fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}
/// The root named by a legacy goal starting `Continues M<n>.`.
fn legacy(goal: &str) -> Option<&str> {
    let rest = goal.strip_prefix("Continues M")?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    (digits > 0 && !rest.starts_with('0') && rest[digits..].starts_with('.'))
        .then(|| &goal["Continues ".len().."Continues M".len() + digits])
}
/// `spawned NAME (interface)` at the end of a log line.
fn interface_spawn(line: &[u8]) -> bool {
    let head = line.strip_suffix(b" (interface)").unwrap_or_default();
    let name = |i: usize| i + 1 < head.len() && head[..i].ends_with(b"spawned");
    head.iter().rposition(|b| *b == b' ').is_some_and(name)
}
/// pathlib-style join: an absolute doc wins and redundant separators go.
fn join(base: &str, doc: &str) -> String {
    Path::new(base)
        .join(doc)
        .components()
        .collect::<PathBuf>()
        .to_string_lossy()
        .into_owned()
}
fn documents(io: &mut impl Io, raw: &[u8]) -> Result<Vec<String>> {
    let repo = io.repo()?;
    let worktree = text_of(raw, "worktree");
    let mut docs = vec![];
    for line in lines(raw) {
        if let Some(doc) = line.strip_prefix(b"doc=") {
            let mut root = b"doc-root=worktree:".to_vec();
            root.extend(doc);
            let base = if lines(raw).any(|l| l == root) {
                &worktree
            } else {
                &repo
            };
            if base.is_empty() {
                return Err("document has no worktree".into());
            }
            docs.push(join(base, &decode(doc)));
        }
    }
    Ok(docs)
}
fn describe(docs: &[String]) -> String {
    if docs.is_empty() {
        return "none registered".into();
    }
    docs.iter().map(|d| format!("{d}; ")).collect()
}
pub struct Request<'a> {
    pub mid: &'a str,
    pub author: &'a str,
    pub body: &'a str,
    pub dependent: bool,
    pub explicit: &'a str,
    pub landing: bool,
}

/// The child's start: (base-branch, base-commit, selected base, start note).
fn start(io: &mut impl Io, r: &Request, branch: &str, base: &str) -> Result<[String; 4]> {
    if !r.dependent {
        return Ok([base.into(), String::new(), base.into(), String::new()]);
    }
    if branch.is_empty() {
        return Err("parent mission has no branch".into());
    }
    let commit = io
        .tip(branch)
        .ok_or("parent mission branch tip not found")?;
    Ok(if r.explicit.is_empty() {
        let selected = format!("{branch} at {commit}");
        [branch.into(), commit, selected, String::new()]
    } else {
        let start = format!(" Selected start: {branch} at {commit}.");
        [base.into(), commit, base.into(), start]
    })
}

/// A legacy `Continues M<n>.` goal names the root of a plain parent ID.
fn root(parent: &str, raw: &[u8]) -> String {
    match legacy(&text_of(raw, "goal")) {
        Some(root) if !parent.contains('-') => root.to_owned(),
        _ => parent.split('-').next().unwrap_or_default().to_owned(),
    }
}

type Child = (PathBuf, String);
/// Write the sub-mission and return its path and brief.
fn continuation(io: &mut impl Io, r: &Request, at: &Path, raw: &[u8], base: &str) -> Result<Child> {
    let (parent, branch) = (stem(at), text_of(raw, "branch"));
    let root = root(&parent, raw);
    let parent_docs = describe(&documents(io, raw)?);
    let source = at.with_file_name(format!("{root}.mission"));
    if !io.is_file(&source) {
        return Err("continuation root mission not found".into());
    }
    let [target, commit, selected, start] = start(io, r, &branch, base)?;
    let source_raw = io.read(&source)?;
    let docs = documents(io, &source_raw)?;
    let mid = io.allocate(&root)?;
    let now = io.now()?;
    let child = at.with_file_name(format!("{mid}.mission"));
    let goal = format!(
        "Continues {root}. {}",
        r.body.replace(['\t', '\n', '\r'], " ")
    );
    let edits = [
        ("id", mid.as_str()),
        ("title", &title(r.body)),
        ("owner", r.author),
        ("status", "active"),
        ("created", &now),
        ("updated", &now),
        ("goal", &goal),
        ("parent", &parent),
        ("base-branch", &target),
        ("base-commit", &commit),
    ];
    io.create(
        &child,
        &edits.map(|(k, v)| (k.into(), v.into())).into(),
        &docs,
    )?;
    let (root_docs, body) = (describe(&docs), r.body);
    let brief = format!(
        "Continues {root}. Parent mission: {parent}. Parent plan/docs: {parent_docs}. \
         Root plan/docs: {root_docs}. Independent work starts from {base}. \
         Dependent work starts from parent branch {branch} at its latest commit, and {parent} \
         must land into {base} first. Rebase and land into {base}. Selected base: {selected}.{start} \
         Create a separate branch/worktree; do not share the parent branch. {body}",
    );
    Ok((child, brief))
}

const FAILED: [&str; 2] = [
    "spawn failed",
    "send spawn failed; inspect any partial interface before retrying",
];
const MISSING: [&str; 2] = [
    "identity missing",
    "send spawn returned without an interface membership entry; inspect before retrying",
];

fn spawn(io: &mut impl Io, path: &Path, author: &str, brief: &str, action: &str) -> Result<()> {
    let id = stem(path);
    let log = path.with_extension("log");
    let before = io.read(&log)?.iter().filter(|b| **b == b'\n').count();
    let mut args = vec!["tmux-spawn", "--from", author, "--role", "interface"];
    args.extend(["--member", "--mission", &id, brief]);
    let success = io.run(&args)?;
    let _lock = io.writer()?;
    let raw = io.read(&log)?;
    let owner = lines(&raw)
        .skip(before)
        .filter_map(record::member)
        .filter(|(_, role)| *role == b"interface")
        .last()
        .map(|(name, _)| decode(name));
    let Some(owner) = owner.filter(|_| success) else {
        let [problem, text] = if success { MISSING } else { FAILED };
        let status = vec![("status".into(), "needs-decision".into())];
        io.update(path, author, status, "", "")?;
        io.update(path, author, vec![], "decision-request", text)?;
        let message = format!("{id}: interface {problem}; mission marked needs-decision");
        return Err(message.into());
    };
    io.update(path, author, vec![("owner".into(), owner.clone())], "", "")?;
    drop(_lock);
    io.print(&format!("{id}: {action} {owner}"))
}

/// Brief for the live interface, or for a new one on the same mission with
/// recent log context when it replaces an earlier one.
fn same(
    io: &mut impl Io,
    r: &Request,
    raw: &[u8],
    log: &[u8],
    base: &str,
    live: bool,
) -> Result<String> {
    let (mid, body) = (r.mid, r.body);
    let (title, owner) = (text_of(raw, "title"), text_of(raw, "owner"));
    if live {
        let brief = format!(
            "[{mid} {title}] Project base branch: {base}. Rebase and land into {base}. {body}"
        );
        return Ok(brief);
    }
    let docs = describe(&documents(io, raw)?);
    let mut brief = format!(
        "[{mid} {title}] Plan/docs: {docs}. Project base branch: {base}. \
         Independent work starts from {base}; rebase and land into {base}. {body}"
    );
    let entries: Vec<&[u8]> = lines(log).collect();
    if entries.iter().any(|l| interface_spawn(l)) {
        let recent = decode(&entries[entries.len().saturating_sub(10)..].join(&b'\n'));
        let recent = recent.trim_end_matches('\n');
        brief += &format!(" Take over this mission from {owner}. Recent mission log:\n{recent}");
    }
    Ok(brief)
}

/// Serialize dispatch per parent. Spawn and delivery re-enter mission log,
/// so the project lock must end before either external command. Declared
/// first, the send guard is released last.
pub fn send<I: Io>(io: &mut I, r: &Request) -> Result<()> {
    let _dispatch: I::Guard;
    let (live, path, brief, action, used, maximum, owner);
    {
        let _lock = io.writer()?;
        let found = io.existing(r.mid)?;
        let raw = io.read(&found)?;
        let status = text_of(&raw, "status");
        if status == "done" {
            return Err("cannot send to a done mission".into());
        }
        _dispatch = io.send_guard(r.mid)?;
        let base = match r.explicit {
            "" => io.base()?,
            explicit => explicit.to_owned(),
        };
        let log = io.read(&found.with_extension("log"))?;
        (used, maximum) = (record::helpers(&log), io.limit());
        let landing = r.landing || status == "ready-to-push";
        if landing && r.dependent {
            return Err("--landing cannot be combined with --from-parent".into());
        }
        owner = text_of(&raw, "owner");
        // One past `usize` is never reached, as with Python's integers.
        let full = maximum.parse::<usize>().is_ok_and(|n| used >= n);
        let rotate = full && !landing;
        live = !rotate && io.live(&owner)?;
        (path, brief, action) = if rotate {
            let (path, brief) = continuation(io, r, &found, &raw, &base)?;
            (path, brief, "sub-mission")
        } else {
            let brief = same(io, r, &raw, &log, &base, live)?;
            if !live && !landing {
                let active = vec![("status".into(), "active".into())];
                io.update(&found, r.author, active, "", "")?;
            }
            (found, brief, "spawned")
        };
    }
    if !live {
        return spawn(io, &path, r.author, &brief, action);
    }
    let mid = r.mid;
    if !io.run(&["tmux-ask", "--from", r.author, &owner, &brief])? {
        return Err(format!("{mid}: task delivery to {owner} failed").into());
    }
    io.print(&format!("{mid}: {used}/{maximum} helpers; sent to {owner}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::cli::Error;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Fake {
        files: HashMap<PathBuf, Vec<u8>>,
        live: bool,
        limit: String,
        spawn_logs: bool,
        events: Vec<String>,
        out: Vec<String>,
    }
    impl Io for Fake {
        type Guard = ();
        fn writer(&mut self) -> Result<()> {
            self.events.push("lock".into());
            Ok(())
        }
        fn send_guard(&mut self, mid: &str) -> Result<()> {
            self.events.push(format!("guard {mid}"));
            Ok(())
        }
        fn existing(&mut self, mid: &str) -> Result<PathBuf> {
            let p = PathBuf::from(format!("/m/{mid}.mission"));
            if self.files.contains_key(&p) {
                Ok(p)
            } else {
                Err("unknown mission ID".into())
            }
        }
        fn is_file(&mut self, path: &Path) -> bool {
            self.files.contains_key(path)
        }
        fn read(&mut self, path: &Path) -> Result<Vec<u8>> {
            Ok(self.files.get(path).cloned().unwrap_or_default())
        }
        fn base(&mut self) -> Result<String> {
            Ok("main".into())
        }
        fn repo(&mut self) -> Result<String> {
            Ok("/repo".into())
        }
        fn limit(&mut self) -> String {
            self.limit.clone()
        }
        fn live(&mut self, _: &str) -> Result<bool> {
            Ok(self.live)
        }
        fn tip(&mut self, _: &str) -> Option<String> {
            Some("abc".into())
        }
        fn now(&mut self) -> Result<String> {
            Ok("100".into())
        }
        fn allocate(&mut self, root: &str) -> Result<String> {
            Ok(format!("{root}-1"))
        }
        fn create(&mut self, path: &Path, edits: &Edits, docs: &[String]) -> Result<()> {
            let mut raw = record::edited(&[], edits);
            for d in docs {
                raw.extend(format!("doc={d}\n").as_bytes());
            }
            self.files.insert(path.into(), raw);
            Ok(())
        }
        fn update(
            &mut self,
            path: &Path,
            _: &str,
            edits: Edits,
            kind: &str,
            body: &str,
        ) -> Result<()> {
            let raw = self.read(path)?;
            self.files.insert(path.into(), record::edited(&raw, &edits));
            if !kind.is_empty() {
                self.events.push(format!("log {kind}: {body}"));
            }
            Ok(())
        }
        fn run(&mut self, args: &[&str]) -> Result<bool> {
            self.events.push(args[..args.len() - 1].join(" "));
            if args[0] == "tmux-spawn" && self.spawn_logs {
                let log = PathBuf::from(format!("/m/{}.log", args[7]));
                let entry = format!("1\tstub\tprogress\tspawned new-{} (interface)\n", args[7]);
                self.files.entry(log).or_default().extend(entry.as_bytes());
            }
            Ok(true)
        }
        fn print(&mut self, line: &str) -> Result<()> {
            self.out.push(line.into());
            Ok(())
        }
    }
    fn fake(record: &str, log: &str) -> Fake {
        let mut f = Fake {
            limit: "5".into(),
            spawn_logs: true,
            ..Fake::default()
        };
        f.files.insert("/m/M1.mission".into(), record.into());
        f.files.insert("/m/M1.log".into(), log.into());
        f
    }
    fn request(body: &str) -> Request<'_> {
        Request {
            mid: "M1",
            author: "me",
            body,
            dependent: false,
            explicit: "",
            landing: false,
        }
    }

    #[test]
    fn live_interface_gets_the_request() {
        let mut f = fake("id=M1\ntitle=T\nowner=int\nstatus=active\n", "");
        f.live = true;
        send(&mut f, &request("Do it")).unwrap();
        assert_eq!(f.events, ["lock", "guard M1", "tmux-ask --from me int"]);
        assert_eq!(f.out, ["M1: 0/5 helpers; sent to int"]);
    }

    #[test]
    fn closed_interface_is_replaced() {
        let log = "1\tme\tprogress\tspawned old (interface)\n";
        let mut f = fake("title=T\nowner=old\nstatus=plan-ready\ndoc=d.md\n", log);
        send(&mut f, &request("Go")).unwrap();
        assert_eq!(f.out, ["M1: spawned new-M1"]);
        let raw = &f.files[Path::new("/m/M1.mission")];
        assert_eq!(field(raw, "status"), b"active");
        assert_eq!(field(raw, "owner"), b"new-M1");
    }

    #[test]
    fn helper_limit_starts_a_sub_mission() {
        let log = "1\tme\tprogress\tspawned w (worker)\n";
        let mut f = fake("title=T\nowner=o\nstatus=active\nbranch=b\n", log);
        f.limit = "1".into();
        let mut r = request("\n  A \t  title\nrest");
        r.dependent = true;
        send(&mut f, &r).unwrap();
        assert_eq!(f.out, ["M1-1: sub-mission new-M1-1"]);
        let raw = &f.files[Path::new("/m/M1-1.mission")];
        assert_eq!(field(raw, "title"), b"A title");
        assert_eq!(field(raw, "base-branch"), b"b");
        assert_eq!(field(raw, "base-commit"), b"abc");
        assert_eq!(field(raw, "goal"), b"Continues M1.    A    title rest");
    }

    #[test]
    fn missing_membership_marks_needs_decision() {
        let mut f = fake("title=T\nowner=o\nstatus=active\n", "");
        f.spawn_logs = false;
        let err = send(&mut f, &request("Go")).unwrap_err();
        assert!(
            matches!(err, Error::Message(m) if m == "M1: interface identity missing; mission marked needs-decision")
        );
        let raw = &f.files[Path::new("/m/M1.mission")];
        assert_eq!(field(raw, "status"), b"needs-decision");
    }

    #[test]
    fn done_mission_and_landing_conflict_refused() {
        let mut f = fake("status=done\n", "");
        assert!(send(&mut f, &request("x")).is_err());
        let mut f = fake("status=ready-to-push\n", "");
        let mut r = request("x");
        r.dependent = true;
        assert!(matches!(send(&mut f, &r), Err(Error::Message(m)) if m.starts_with("--landing")));
    }

    #[test]
    fn titles_and_text() {
        assert_eq!(title(" \u{1f} \n"), "Follow-up task");
        assert_eq!(title(&"x".repeat(70)), "x".repeat(60));
        assert_eq!(title("a\0\u{ff}b"), "a\u{fffd}b");
        assert!(text(Some(""), || false, || unreachable!()).is_err());
        assert!(text(None, || true, || unreachable!()).is_err());
        assert_eq!(text(Some("-"), || false, || Ok("in".into())).unwrap(), "in");
        assert_eq!(legacy("Continues M12. x"), Some("M12"));
        assert_eq!(legacy("Continues M0. x"), None);
        assert!(interface_spawn(b"1\ta\tnote\tsee spawned x (interface)"));
        assert!(!interface_spawn(b"spawned  (interface)"));
        assert_eq!(join("/r/", "a//b.md"), "/r/a/b.md");
        assert_eq!(join("/r", "/abs/b.md"), "/abs/b.md");
    }
}
