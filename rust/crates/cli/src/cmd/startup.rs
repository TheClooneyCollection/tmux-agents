//! `tmux-agents-startup.sh PANE IDENTITY LAUNCHER [KIND]`: the internal,
//! read-only folder-trust observer for spawned Claude, Codex and Codex
//! profiles. While LAUNCHER lives and the pane keeps its identity, a trust
//! dialog sets `startup-perm` once and tells the parent once; the dialog
//! going away clears it. Every exit runs the bash EXIT trap's guarded
//! cleanup. The observer never sends keys.

use crate::cmd;
use crate::fallback::bin_dir;
use crate::units::Outcome;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::AsRawFd;
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use ta_core::ids::valid_agent_id;
use ta_core::launch::claude_trust_dialog;
use ta_store::{identity::record_get, paths::Paths};
use ta_tmux::cmd::Tmux;
use ta_tmux::prompt::{chain_claude_prompt, chain_prompt_input, pane_agent_id};

const SNAPSHOT: &str = "#{@agent_id}|#{pane_dead}|#{@tracked}|#{pane_in_mode}";
const CODEX_DIALOG: [&str; 4] = [
    "Folder access",
    "Trust this folder?",
    "1. Trust and continue",
    "2. Back to Agent Command Center",
];
const ADVICE: &str =
    " The task has not started. Ask the user to open its pane and choose; do not approve trust automatically.";

/// Set by `trap 'exit 0' TERM INT HUP`.
static SIGNALLED: AtomicBool = AtomicBool::new(false);

/// `exit N` in the bash body; the EXIT trap still runs.
struct Exit(u8);

struct Observer<'a> {
    tmux: &'a Tmux,
    pane: &'a OsStr,
    identity: &'a OsStr,
    kind: &'a OsStr,
    seen: bool,
    announced: bool,
}

pub fn run(args: &[OsString]) -> Outcome {
    // `set -u` reports a missing argument; leave that to bash.
    let [pane, identity, launcher, rest @ ..] = args else {
        return None;
    };
    // Without TMUX, bash's tmux uses the default server; leave that to bash.
    let tmux = Tmux::from_env().ok()?;
    let kind = match rest.first() {
        Some(kind) if !kind.is_empty() => kind.as_os_str(),
        _ => OsStr::new("codex"),
    };
    trap_signals();
    let mut o = Observer {
        tmux: &tmux,
        pane,
        identity,
        kind,
        seen: false,
        announced: false,
    };
    let code = match o.watch(launcher) {
        Ok(()) => 0,
        Err(Exit(code)) => code,
    };
    o.finish();
    Some(ExitCode::from(code))
}

extern "C" fn on_signal(_: libc::c_int) {
    SIGNALLED.store(true, Ordering::SeqCst);
}

/// A non-interactive bash cannot trap a signal ignored on entry, such as
/// `nohup`'s HUP, so those stay ignored.
fn trap_signals() {
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // SAFETY: zeroed sigaction structs are valid, and the handler only
        // stores to an atomic.
        unsafe {
            let mut old: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(signal, std::ptr::null(), &mut old) != 0
                || old.sa_sigaction == libc::SIG_IGN
            {
                continue;
            }
            let mut new: libc::sigaction = std::mem::zeroed();
            new.sa_sigaction = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
            new.sa_flags = libc::SA_RESTART;
            libc::sigemptyset(&mut new.sa_mask);
            libc::sigaction(signal, &new, std::ptr::null_mut());
        }
    }
}

fn interrupted() -> Result<(), Exit> {
    match SIGNALLED.load(Ordering::SeqCst) {
        true => Err(Exit(0)),
        false => Ok(()),
    }
}

/// `kill -0 LAUNCHER`.
fn alive(launcher: &OsStr) -> bool {
    let text = launcher.to_str().unwrap_or("");
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let Ok(pid) = text.parse::<libc::pid_t>() else {
        return false;
    };
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// `$(...)`: stdout without its trailing newlines.
fn trimmed(mut out: Vec<u8>) -> Vec<u8> {
    while out.last() == Some(&b'\n') {
        out.pop();
    }
    out
}

/// `IFS='|' read -r A B C D <<< "$snapshot"`: the first line, the last
/// name taking the rest. A rest of one field and its delimiter drops the
/// delimiter, as bash does.
fn fields(snapshot: &[u8]) -> [&[u8]; 4] {
    let line = snapshot.split(|&b| b == b'\n').next().unwrap_or_default();
    let mut parts = line.splitn(4, |&b| b == b'|');
    let mut out: [&[u8]; 4] = std::array::from_fn(|_| parts.next().unwrap_or_default());
    if let Some(field) = out[3].strip_suffix(b"|") {
        if !field.contains(&b'|') {
            out[3] = field;
        }
    }
    out
}

fn contains(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}

impl Observer<'_> {
    fn watch(&mut self, launcher: &OsStr) -> Result<(), Exit> {
        let mut remaining = 120;
        while alive(launcher) {
            interrupted()?;
            let args: [&OsStr; 5] = [
                "display-message".as_ref(),
                "-p".as_ref(),
                "-t".as_ref(),
                self.pane,
                SNAPSHOT.as_ref(),
            ];
            let snapshot = self.tmux.checked(&args).map_err(|_| Exit(0))?;
            let [current, dead, tracked, in_mode] = fields(&snapshot);
            if current != self.identity.as_bytes() || dead != b"0" || tracked != b"1" {
                return Err(Exit(0));
            }
            if in_mode != b"1" {
                self.step()?;
            }
            // Bound unknown startup screens; a detected trust dialog stays
            // visible until resolved, the pane exits, or its identity changes.
            if !self.seen {
                remaining -= 1;
                if remaining <= 0 {
                    return Err(Exit(0));
                }
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        Ok(())
    }

    fn step(&mut self) -> Result<(), Exit> {
        if !self.trust_dialog()? {
            if self.seen {
                self.finish();
                self.seen = false;
            }
            return Ok(());
        }
        if self.seen {
            return Ok(());
        }
        interrupted()?;
        work(&self.perm("on")).map_err(Exit)?;
        self.seen = true;
        if !self.announced && self.owned() {
            self.announced = true;
            self.announce()?;
        }
        Ok(())
    }

    /// `PANE startup-perm VALUE "" IDENTITY KIND` for `_agent_work`.
    fn perm<'v>(&'v self, value: &'v str) -> [&'v OsStr; 6] {
        let op = "startup-perm".as_ref();
        [
            self.pane,
            op,
            value.as_ref(),
            "".as_ref(),
            self.identity,
            self.kind,
        ]
    }

    /// `[ "$(pane_agent_id "$pane")" = "$identity" ]`.
    fn owned(&self) -> bool {
        pane_agent_id(self.tmux, self.pane).unwrap_or_default() == self.identity
    }

    /// `$(tmux capture-pane -p [-J] -t PANE 2>/dev/null) || exit 0`.
    fn capture(&self, joined: bool) -> Result<Vec<u8>, Exit> {
        let mut args: Vec<&OsStr> = vec!["capture-pane".as_ref(), "-p".as_ref()];
        if joined {
            args.push("-J".as_ref());
        }
        args.extend(["-t".as_ref(), self.pane]);
        self.tmux.checked(&args).map(trimmed).map_err(|_| Exit(0))
    }

    /// `trust_dialog`. `Err(Exit(0))` is a ready prompt: nothing to watch.
    fn trust_dialog(&self) -> Result<bool, Exit> {
        if self.kind == "claude" {
            // Keep physical rows separate. The first choice also uses the prompt glyph.
            let screen = self.capture(false)?;
            if claude_trust_dialog(&String::from_utf8_lossy(&screen)) {
                return Ok(true);
            }
            // The selector may have appeared between the capture and cursor check.
            if chain_claude_prompt(self.tmux, self.pane, self.identity) {
                return Err(Exit(0));
            }
            return Ok(false);
        }
        // Codex can quote the entire dialog above a ready prompt.
        if chain_prompt_input(self.tmux, self.pane, self.identity, "›".as_bytes(), b"") {
            return Err(Exit(0));
        }
        let screen = self.capture(true)?;
        Ok(CODEX_DIALOG.iter().all(|text| contains(&screen, text)))
    }

    /// Tell the parent once that the task has not started. The record
    /// exists before the child runs; `@parent` is attached by the spawning
    /// caller afterwards and can still be empty here.
    fn announce(&self) -> Result<(), Exit> {
        let dir = Paths::from_env().sessions_dir();
        let id = self.identity.to_string_lossy();
        let parent_id = record_get(&dir, &id, b"parent").ok_or(Exit(1))?;
        if parent_id.is_empty() {
            return Ok(());
        }
        let parent = self.find_pane_by_id(&parent_id)?;
        if parent.is_empty() {
            return Ok(());
        }
        let mut text = record_get(&dir, &id, b"name").unwrap_or_default();
        text.extend_from_slice(match self.kind == "claude" {
            true => b" asks: trust this folder?".as_slice(),
            false => b" is waiting for folder trust confirmation.".as_slice(),
        });
        text.extend_from_slice(ADVICE.as_bytes());
        // In the background, as `&`; nothing waits for it.
        let _ = Command::new(bin_dir().join("tmux-ask"))
            .arg("--system-notice")
            .arg(OsStr::from_bytes(&parent))
            .arg(OsStr::from_bytes(&text))
            .arg("tmux-agents")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        Ok(())
    }

    /// `find_pane_by_id ID` under `set -e -o pipefail`: an invalid ID or a
    /// failed `list-panes` exits the observer.
    fn find_pane_by_id(&self, id: &[u8]) -> Result<Vec<u8>, Exit> {
        let valid = std::str::from_utf8(id).is_ok_and(valid_agent_id);
        if !valid {
            return Err(Exit(1));
        }
        let mut list = self.tmux.command();
        list.args(["list-panes", "-a", "-F", "#{pane_id} #{@agent_id}"]);
        let out = list.stdin(Stdio::null()).stderr(Stdio::inherit()).output();
        let out = out.map_err(|_| Exit(127))?;
        if !out.status.success() {
            return Err(Exit(out.status.code().map_or(1, |c| c as u8)));
        }
        let pane = out.stdout.split(|&b| b == b'\n').find_map(|line| {
            let mut words = line
                .split(u8::is_ascii_whitespace)
                .filter(|w| !w.is_empty());
            let pane = words.next()?;
            (words.next()? == id).then(|| pane.to_vec())
        });
        Ok(pane.unwrap_or_default())
    }

    /// The EXIT trap. Identity is checked again under the accounting lock
    /// before any mutation.
    fn finish(&self) {
        if !self.seen || !self.owned() {
            return;
        }
        let _ = quiet(|| work(&self.perm("")));
    }
}

/// `_agent_work ARGS...`: the work unit in this process, else lib.sh's.
fn work(args: &[&OsStr]) -> Result<(), u8> {
    let argv: Vec<OsString> = args.iter().map(|a| a.to_os_string()).collect();
    if let Some(code) = crate::trace::call("work", || cmd::work::run(&argv)) {
        return if code == ExitCode::SUCCESS {
            Ok(())
        } else {
            Err(1)
        };
    }
    let ran = Command::new("/bin/bash")
        .arg("-c")
        .arg(r#"source "$0/lib.sh" && _agent_work "$@""#)
        .arg(bin_dir())
        .args(args)
        .status();
    match ran {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(s.code().map_or(1, |c| c as u8)),
        Err(_) => Err(127),
    }
}

/// `2>/dev/null` around `f`.
fn quiet<T>(f: impl FnOnce() -> T) -> T {
    let null = File::options().write(true).open("/dev/null");
    // SAFETY: dup has no preconditions; a failure leaves stderr as it is.
    let saved = unsafe { libc::dup(2) };
    let redirected = match (&null, saved >= 0) {
        // SAFETY: both descriptors stay open for the call.
        (Ok(file), true) => (unsafe { libc::dup2(file.as_raw_fd(), 2) }) >= 0,
        _ => false,
    };
    let out = f();
    if redirected {
        // SAFETY: saved is the original stderr, still open.
        unsafe { libc::dup2(saved, 2) };
    }
    if saved >= 0 {
        // SAFETY: saved is ours and closed exactly once.
        unsafe { libc::close(saved) };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_fields_split_like_read() {
        assert_eq!(fields(b"a1|0|1|0\n"), [&b"a1"[..], b"0", b"1", b"0"]);
        assert_eq!(fields(b"a1|0"), [&b"a1"[..], b"0", b"", b""]);
        assert_eq!(fields(b"a|b|c|d|e"), [&b"a"[..], b"b", b"c", b"d|e"]);
        assert_eq!(fields(b"a|b|c|d|"), [&b"a"[..], b"b", b"c", b"d"]);
        assert_eq!(fields(b"a|b|c||"), [&b"a"[..], b"b", b"c", b""]);
        assert_eq!(fields(b"a|b|c|d||"), [&b"a"[..], b"b", b"c", b"d||"]);
        assert_eq!(fields(b"a|b|c|d|e|"), [&b"a"[..], b"b", b"c", b"d|e|"]);
    }

    #[test]
    fn launcher_must_be_a_live_pid() {
        assert!(alive(OsStr::new(&std::process::id().to_string())));
        for bad in ["", "abc", "+1", "12x", "-"] {
            assert!(!alive(OsStr::new(bad)), "{bad}");
        }
    }

    #[test]
    fn missing_arguments_decline() {
        let args: Vec<OsString> = vec!["%1".into(), "a1".into()];
        assert!(run(&args).is_none());
    }
}
