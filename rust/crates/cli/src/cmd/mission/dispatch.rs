//! `mission send` I/O: files, locks and child commands for `send::Io`.
use super::{check_signal, deliver, limit, now, shell};
use crate::fallback::bin_dir;
use std::{
    env,
    ffi::OsString,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::AtomicI32,
};
use ta_core::mission::{
    cli::{self, Args, Error, Result},
    record, send,
};
use ta_store::mission_store::{self as store, Update};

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
// Keep trailing newlines and the shared two-second stdin timeout.
fn read_stdin() -> Result<String> {
    let out = Command::new("bash")
        .args([
            "-c",
            r#"set -euo pipefail; . "$1/lib.sh"; shift; text=''
            read_message_stdin text 'supply text as an argument or on stdin (close stdin when finished)'
            printf '%s.' "$text" "#,
            "tmux-agents-mission",
        ])
        .arg(bin_dir())
        .stdin(Stdio::inherit())
        .stderr(Stdio::inherit())
        .output()?;
    if !out.status.success() {
        return Err(Error::Exit(out.status.code().unwrap_or(1) as u8));
    }
    let mut raw = out.stdout;
    while raw.last() == Some(&b'\n') {
        raw.pop();
    }
    raw.pop();
    Ok(record::decode(&raw))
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
        shell("project_base_branch", &[])
    }
    fn repo(&mut self) -> Result<String> {
        shell("mission_root", &[])
    }
    fn limit(&mut self) -> String {
        limit()
    }
    fn live(&mut self, owner: &str) -> Result<bool> {
        let script = r#"
            pane="$(find_pane "$1" 2>/dev/null)" || exit 0
            if [ -n "$pane" ] &&
               [ "$(tmux show-option -pqv -t "$pane" @role 2>/dev/null)" = interface ] &&
               [ "$(tmux display-message -p -t "$pane" '#{pane_dead}' 2>/dev/null)" = 0 ]; then
              printf live
            fi"#;
        Ok(!shell(script, &[owner])?.is_empty())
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
                Command::new(args[0])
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
