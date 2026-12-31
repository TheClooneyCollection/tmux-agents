//! `mission send` I/O: files, locks and child commands for `send::Io`.
use super::{check_signal, deliver, limit, now, pwd};
use crate::cmd::ask_parse::read_message_stdin;
use std::{
    env,
    ffi::{OsStr, OsString},
    io::{self, Write},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::AtomicI32,
};
use ta_core::list::timefmt::{looks_numeric, number};
use ta_core::mission::{
    cli::{self, Args, Error, Result},
    record, send,
};
use ta_store::mission_store::{self as store, Update};
use ta_store::paths::mission_root;

/// The send text, read before the author is resolved, as in Python.
pub fn text(a: &Args) -> Result<String> {
    if a.command != "send" {
        return Ok(String::new());
    }
    // SAFETY: isatty only inspects descriptor 0.
    let terminal = || unsafe { libc::isatty(0) } == 1;
    send::text(a.args.get(1).copied(), terminal, read_stdin)
}
pub fn send(dir: &Path, signal: &AtomicI32, a: &Args, author: &str, body: &str) -> Result<()> {
    let request = send::Request {
        mid: a.args[0],
        author,
        body,
        dependent: a.has("--from-parent"),
        explicit: a.get("--base"),
        landing: a.has("--landing"),
    };
    send::send(&mut Dispatch { dir, signal }, &request)
}
pub fn branch(name: &str) -> bool {
    Command::new("git")
        .args(["check-ref-format", &format!("refs/heads/{name}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
// Keep trailing newlines and the shared two-second stdin timeout. Bash
// variables cannot hold NUL, so those bytes are dropped.
fn read_stdin() -> Result<String> {
    let hint = "supply text as an argument or on stdin (close stdin when finished)";
    match read_message_stdin(hint) {
        Ok(mut raw) => {
            raw.retain(|&b| b != 0);
            Ok(record::decode(&raw))
        }
        Err(e) => {
            eprint!("{}", e.message("tmux-agents-mission"));
            Err(Error::Exit(e.status))
        }
    }
}
/// `$(git ARGS...)`: stdout without trailing newlines, and the status.
fn git(args: &[&str], stderr: Stdio) -> io::Result<(Option<i32>, Vec<u8>)> {
    let out = Command::new("git").args(args).stderr(stderr).output()?;
    let mut text = out.stdout;
    while text.last() == Some(&b'\n') {
        text.pop();
    }
    Ok((out.status.code(), text))
}
/// `project_base_branch`: `chain.baseBranch` from the worktree's
/// `.tmux-agents.conf`, else `main`.
fn base_branch() -> Result<String> {
    let top = git(&["rev-parse", "--show-toplevel"], Stdio::null());
    let (status, root) = top.unwrap_or_default();
    if status != Some(0) {
        return Ok("main".into());
    }
    let conf = Path::new(OsStr::from_bytes(&root)).join(".tmux-agents.conf");
    let mut base = "main".to_owned();
    if conf.is_file() {
        let conf = conf.to_string_lossy();
        let args = ["config", "--file", &conf, "--get", "chain.baseBranch"];
        match git(&args, Stdio::inherit()).unwrap_or_default() {
            (Some(0), value) => base = String::from_utf8_lossy(&value).into_owned(),
            (Some(1), _) => {}
            _ => return Err(Error::Message("cannot read .tmux-agents.conf".into())),
        }
    }
    if !branch(&base) {
        return Err(Error::Message("invalid chain.baseBranch".into()));
    }
    Ok(base)
}
/// awk `$2 == n`: numeric when both sides look numeric.
fn awk_eq(field: &str, value: &str) -> bool {
    match looks_numeric(field.as_bytes()) && looks_numeric(value.as_bytes()) {
        true => number(field.as_bytes()) == number(value.as_bytes()),
        false => field == value,
    }
}
/// `tmux ARGS... 2>/dev/null`: stdout without trailing newlines, if it ran.
fn tmux_quiet(args: &[&str]) -> Option<String> {
    let out = ta_tmux::cmd::command()
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    out.status
        .success()
        .then(|| text.trim_end_matches('\n').to_owned())
}
/// The owner is a live interface pane. Plain `tmux`, as bash runs it, so
/// a shell without TMUX still reaches the default server.
fn live_interface(owner: &str) -> bool {
    let Some(rows) = tmux_quiet(&["list-panes", "-a", "-F", "#{pane_id} #{@agent}"]) else {
        return false;
    };
    let hit = rows.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let pane = words.next().unwrap_or("");
        awk_eq(words.next().unwrap_or(""), owner).then_some(pane)
    });
    let Some(pane) = hit.filter(|p| !p.is_empty()) else {
        return false;
    };
    let role = tmux_quiet(&["show-option", "-pqv", "-t", pane, "@role"]);
    let dead = tmux_quiet(&["display-message", "-p", "-t", pane, "#{pane_dead}"]);
    role.unwrap_or_default() == "interface" && dead.unwrap_or_default() == "0"
}
fn os(text: &str) -> OsString {
    use std::os::unix::ffi::OsStringExt;
    OsString::from_vec(record::encode(text))
}
/// Send's files, locks and child commands for one mission directory;
/// `signal` is the deferred-signal flag checked before locking and launching.
struct Dispatch<'a> {
    dir: &'a Path,
    signal: &'a AtomicI32,
}
impl send::Io for Dispatch<'_> {
    type Guard = ta_store::lock::DirectoryLock;
    fn writer(&mut self) -> Result<Self::Guard> {
        check_signal(self.signal)?;
        store::writer(self.dir)
    }
    fn send_guard(&mut self, mid: &str) -> Result<Self::Guard> {
        store::send_guard(self.dir, mid)
    }
    fn existing(&mut self, mid: &str) -> Result<PathBuf> {
        store::existing(self.dir, mid)
    }
    fn is_file(&mut self, path: &Path) -> bool {
        path.is_file()
    }
    fn read(&mut self, path: &Path) -> Result<Vec<u8>> {
        store::read(path)
    }
    fn base(&mut self) -> Result<String> {
        base_branch()
    }
    fn repo(&mut self) -> Result<String> {
        let root = mission_root(&pwd()).map_err(|_| Error::Exit(1))?;
        Ok(root.to_string_lossy().into_owned())
    }
    fn limit(&mut self) -> String {
        limit()
    }
    fn live(&mut self, owner: &str) -> Result<bool> {
        Ok(live_interface(owner))
    }
    fn tip(&mut self, branch: &str) -> Option<String> {
        let mut spec = os(branch);
        spec.push("^{commit}");
        let out = Command::new("git")
            .args(["rev-parse", "--verify", "--end-of-options"])
            .arg(spec)
            .stderr(Stdio::null())
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().into())
    }
    fn now(&mut self) -> Result<String> {
        now()
    }
    fn allocate(&mut self, root: &str) -> Result<String> {
        store::allocate(self.dir, root)
    }
    fn create(&mut self, path: &Path, edits: &record::Edits, docs: &[String]) -> Result<()> {
        use ta_store::{atomic, board_git};
        let mut data = record::edited(&[], edits);
        let cwd = env::current_dir()?;
        for doc in docs {
            let p = cwd.join(board_git::expand(doc));
            if !p.is_file() {
                let shown = p.display();
                return Err(Error::Plain(format!("document file not found: {shown}")));
            }
            let mut repo = board_git::repo_root(&cwd.to_string_lossy());
            if repo.is_empty() {
                repo = cwd.display().to_string()
            }
            let canonical = p.canonicalize()?;
            let (root, doc) = board_git::document(&canonical.to_string_lossy(), &repo, "", true)
                .ok_or_else(|| format!("cannot classify document: {}", p.display()))?;
            cli::valid(&doc, "--doc")?;
            data = record::document(&data, root, &doc);
        }
        atomic::replace(path, &data, None, None).map_err(|e| match e {
            atomic::ReplaceError::TemporaryRecordError(_) => {
                "cannot create temporary record".into()
            }
            _ => "cannot publish mission record".into(),
        })
    }
    fn update(
        &mut self,
        path: &Path,
        author: &str,
        edits: record::Edits,
        kind: &str,
        body: &str,
    ) -> Result<()> {
        Update {
            author,
            now: &now()?,
            kind,
            body,
            edits,
            docs: vec![],
        }
        .save(path)
        .map(|_| ())
    }
    fn run(&mut self, args: &[&str]) -> Result<bool> {
        check_signal(self.signal)?;
        deliver(
            self.signal,
            args[0],
            || {
                crate::self_exe::self_exe(args[0])
                    .args(args[1..].iter().map(|a| os(a)))
                    .stdout(io::stderr())
                    .status()
                    .map(|s| s.success())
            },
            io::stderr(),
        )
    }
    fn print(&mut self, line: &str) -> Result<()> {
        let mut out = record::encode(line);
        out.push(b'\n');
        Ok(io::stdout().write_all(&out)?)
    }
}
