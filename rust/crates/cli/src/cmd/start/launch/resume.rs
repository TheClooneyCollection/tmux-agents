//! `chain_resume_deliver` and its helpers from
//! `bin/tmux-agents-chain-resume.sh` (M151 T97e3): a resumed Claude main
//! gets `/rc`, then the chain prompt, each only at an empty prompt in a
//! pane this launch still owns. `chain_resume_validate` checks
//! `--main-resume` for PREPARE (T97e4).
use super::shell::Ctx;
use std::{
    ffi::{OsStr, OsString},
    io::Write,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Condvar, Mutex, PoisonError},
    thread::{self, JoinHandle},
    time::Duration,
};
use ta_core::{codex_homes, launch};
use ta_tmux::{cmd::Tmux, options, prompt};

/// `sleep .1` between polls.
const POLL: Duration = Duration::from_millis(100);
/// `attempt<600`: polls that count against the prompt budget.
const BUDGET: u32 = 600;

/// The launcher's `kill -TERM`: wakes any wait and ends the delivery.
#[derive(Default)]
struct Stop {
    stopped: Mutex<bool>,
    wake: Condvar,
}

impl Stop {
    /// `sleep`, cut short by `stop`; `false` once stopped.
    fn pause(&self, pause: Duration) -> bool {
        let guard = self.stopped.lock().unwrap_or_else(PoisonError::into_inner);
        let (guard, _) = self
            .wake
            .wait_timeout_while(guard, pause, |stopped| !*stopped)
            .unwrap_or_else(PoisonError::into_inner);
        !*guard
    }

    fn live(&self) -> bool {
        !*self.stopped.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn stop(&self) {
        *self.stopped.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.wake.notify_all();
    }
}

/// `$(...)`: stdout without its trailing newlines.
fn trimmed(mut out: Vec<u8>) -> Vec<u8> {
    while out.last() == Some(&b'\n') {
        out.pop();
    }
    out
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    let needle = needle.as_bytes();
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// A delay `sleep` reads as plain decimal seconds.
fn seconds(delay: &OsStr) -> Option<Duration> {
    let text = delay.to_str()?;
    let plain = text.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && text.bytes().filter(|&b| b == b'.').count() <= 1
        && text.bytes().any(|b| b.is_ascii_digit());
    plain
        .then(|| text.parse::<f64>().ok())
        .flatten()
        .and_then(|s| Duration::try_from_secs_f64(s).ok())
}

fn os(s: &str) -> &OsStr {
    OsStr::new(s)
}

/// One delivery: the pane, the identity that must still own it, and the stop.
struct Target {
    tmux: Tmux,
    pane: OsString,
    identity: OsString,
    stop: Arc<Stop>,
}

impl Target {
    fn command(&self, args: &[&OsStr]) -> Command {
        let mut cmd = self.tmux.command();
        cmd.args(args).stdin(Stdio::null()).stderr(Stdio::inherit());
        cmd
    }

    /// `tmux ARGS || return 1`, never after a stop.
    fn send(&self, args: &[&OsStr]) -> bool {
        self.stop.live() && self.command(args).status().is_ok_and(|s| s.success())
    }

    /// `x="$(tmux ARGS)"`, `None` when tmux fails.
    fn out(&self, args: &[&OsStr]) -> Option<Vec<u8>> {
        let out = self.command(args).output().ok()?;
        out.status.success().then(|| trimmed(out.stdout))
    }

    /// `[ "$(pane_agent_id "$pane")" = "$identity" ]`.
    fn owned(&self) -> bool {
        prompt::pane_agent_id(&self.tmux, &self.pane).unwrap_or_default() == self.identity
    }

    fn capture(&self) -> Option<Vec<u8>> {
        self.out(&[os("capture-pane"), os("-p"), os("-t"), &self.pane])
    }

    fn keys(&self, keys: &[&str]) -> bool {
        let mut args = vec![os("send-keys"), os("-t"), &self.pane];
        args.extend(keys.iter().map(|k| os(k)));
        self.send(&args)
    }

    /// `sleep "$delay"`: an unusual value goes to `sleep` itself, as bash's
    /// does, so its error and status stay the same.
    fn settle(&self, delay: &OsStr) -> bool {
        match seconds(delay) {
            Some(pause) => self.stop.pause(pause),
            None => {
                let status = Command::new("sleep")
                    .arg(delay)
                    .stdin(Stdio::null())
                    .status();
                status.is_ok_and(|s| s.success()) && self.stop.live()
            }
        }
    }

    /// `chain_rc_dialog`: `/rc` on a connected conversation opened its
    /// management dialog. Escape is its documented Continue action.
    fn rc_dialog(&self) -> bool {
        let mode = [os("display"), os("-p"), os("-t"), &self.pane];
        let mode = [&mode[..], &[os("#{pane_in_mode}")]].concat();
        if self.out(&mode).unwrap_or_default() == b"1" {
            return false;
        }
        let Some(screen) = self.capture() else {
            return false;
        };
        contains(&screen, "Remote Control")
            && contains(&screen, "Disconnect this session")
            && contains(&screen, "❯ Continue")
            && contains(&screen, "Enter to select · Esc to continue")
    }

    /// `chain_wait_claude_prompt`. A trust decision has no deadline; the
    /// pane's ownership is still checked on every poll.
    fn wait_prompt(&self, mut allow_rc_dialog: bool) -> bool {
        let poll = || {
            if !self.owned() {
                return Poll::Lost;
            }
            let Some(screen) = self.capture() else {
                return Poll::Lost;
            };
            if launch::claude_trust_dialog(&String::from_utf8_lossy(&screen)) {
                return Poll::Trust;
            }
            if prompt::chain_claude_prompt(&self.tmux, &self.pane, &self.identity) {
                return Poll::Ready;
            }
            if allow_rc_dialog && self.rc_dialog() {
                if !self.keys(&["Escape"]) {
                    return Poll::Lost;
                }
                allow_rc_dialog = false;
            }
            Poll::Waiting
        };
        budgeted(BUDGET, poll, || self.stop.pause(POLL))
    }

    /// `printf '%s' "$prompt" | tmux load-buffer -b BUFFER -`.
    fn load(&self, buffer: &OsStr, text: &OsStr) -> bool {
        if !self.stop.live() {
            return false;
        }
        let mut cmd = self.command(&[os("load-buffer"), os("-b"), buffer, os("-")]);
        let Ok(mut child) = cmd.stdin(Stdio::piped()).spawn() else {
            return false;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        child.wait().is_ok_and(|s| s.success())
    }

    /// `chain_resume_deliver PANE IDENTITY PROMPT`.
    fn deliver(&self, text: &OsStr) -> bool {
        // Match tmux-ask's configurable paste-to-Enter settling interval.
        let mut settings = options::settings(None);
        let delay = options::get(
            &mut settings,
            "TMUX_ASK_ENTER_DELAY",
            "@tmux_agents_ask_enter_delay",
            "0.5",
        );
        let pane = self.pane.to_string_lossy();
        let suffix = pane.strip_prefix('%').unwrap_or(&pane);
        let buffer = OsString::from(format!("tmux-chain-{}-{suffix}", std::process::id()));
        let paste = [os("paste-buffer"), os("-p"), os("-d"), os("-b"), &buffer];
        let paste = [&paste[..], &[os("-t"), &self.pane]].concat();
        self.wait_prompt(false)
            && self.keys(&["-l", "/rc"])
            && self.settle(&delay)
            && self.owned()
            && self.keys(&["Enter"])
            && self.settle(&delay)
            && self.wait_prompt(true)
            && self.load(&buffer, text)
            && self.send(&paste)
            && self.settle(&delay)
            && self.owned()
            && self.keys(&["Enter"])
    }
}

/// One poll of `chain_wait_claude_prompt`.
enum Poll {
    /// The pane changed owner, or tmux failed: stop.
    Lost,
    /// The folder trust dialog is up: wait, outside the budget.
    Trust,
    Ready,
    Waiting,
}

/// Poll until ready. Only `Waiting` polls count against `budget`.
fn budgeted(budget: u32, mut poll: impl FnMut() -> Poll, mut pause: impl FnMut() -> bool) -> bool {
    let mut attempt = 0;
    while attempt < budget {
        match poll() {
            Poll::Lost => return false,
            Poll::Ready => return true,
            Poll::Trust => {}
            Poll::Waiting => attempt += 1,
        }
        if !pause() {
            return false;
        }
    }
    eprintln!("warning: resumed Claude did not reach an empty prompt; chain prompt was not sent");
    false
}

/// The background delivery the launcher runs beside the agent.
pub struct Delivery {
    stop: Arc<Stop>,
    thread: JoinHandle<()>,
}

impl Delivery {
    /// `chain_resume_deliver PANE IDENTITY PROMPT &`. `None` when it cannot
    /// start, as a failed background spawn was ignored.
    pub fn start(pane: &OsStr, identity: &OsStr, text: &OsStr) -> Option<Self> {
        let stop = Arc::new(Stop::default());
        let target = Target {
            tmux: Tmux::from_env_or_plain(),
            pane: pane.to_owned(),
            identity: identity.to_owned(),
            stop: Arc::clone(&stop),
        };
        let text = text.to_owned();
        let thread = thread::Builder::new()
            .name("chain-resume".into())
            .spawn(move || {
                target.deliver(&text);
            })
            .ok()?;
        Some(Self { stop, thread })
    }

    /// `kill -TERM` and `wait`: stop at the next step and wait for it.
    pub fn stop(self) {
        self.stop.stop();
        let _ = self.thread.join();
    }
}

/// The `[[:xdigit:]]` 8-4-4-4-12 shape of a session ID.
fn uuid(id: &[u8]) -> bool {
    let parts: Vec<&[u8]> = id.split(|&b| b == b'-').collect();
    parts.len() == 5
        && parts
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(p, n)| p.len() == n && p.iter().all(u8::is_ascii_hexdigit))
}

/// `find DIR -type f -name 'rollout-*-ID.jsonl' -print -quit` finds one;
/// symbolic links are neither followed nor matched.
fn rollout(dir: &Path, suffix: &[u8]) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let name = entry.file_name();
        let name = name.as_bytes();
        match entry.file_type() {
            Ok(t) if t.is_dir() => rollout(&entry.path(), suffix),
            Ok(t) if t.is_file() => {
                name.len() >= 8 + suffix.len()
                    && name.starts_with(b"rollout-")
                    && name.ends_with(suffix)
            }
            _ => false,
        }
    })
}

/// `chain_resume_validate KIND ID DIR`: warn and refuse a resume ID that
/// the kind cannot resume or its session store lacks.
pub fn validate(cx: &Ctx, kind: &OsStr, id: &OsStr, dir: &OsStr) -> bool {
    let shown = kind.to_string_lossy();
    if !launch::full_agent_kind(kind, &cx.codex_homes) {
        eprintln!("warning: --main-resume is unsupported for '{shown}'; starting a fresh main");
        return false;
    }
    let id_text = id.to_string_lossy();
    if !uuid(id.as_bytes()) {
        eprintln!(
            "warning: --main-resume ID '{id_text}' is missing or malformed; starting a fresh main"
        );
        return false;
    }
    let found = if kind == "claude" {
        let key: Vec<u8> = dir
            .as_bytes()
            .iter()
            .map(|&b| match b {
                b'\n' => b,
                b if b.is_ascii_alphanumeric() => b,
                _ => b'-',
            })
            .collect();
        let mut path = PathBuf::from(cx.or_home("CLAUDE_CONFIG_DIR", "/.claude"));
        path.extend([OsStr::new("projects"), OsStr::from_bytes(&key)]);
        path.push(format!("{id_text}.jsonl"));
        path.is_file()
    } else {
        let home = match codex_homes::home_for(&cx.codex_homes, kind) {
            _ if kind == "codex" => cx.or_home("CODEX_HOME", "/.codex"),
            Some(home) => home.to_owned(),
            None => return false,
        };
        let sessions = Path::new(&home).join("sessions");
        let suffix = [b"-", id.as_bytes(), b".jsonl"].concat();
        let real_dir = std::fs::symlink_metadata(&sessions).is_ok_and(|m| m.is_dir());
        real_dir && rollout(&sessions, &suffix)
    };
    if !found {
        eprintln!("warning: --main-resume ID '{id_text}' was not found for '{shown}' in its session store; starting a fresh main");
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_reads_plain_decimals_only() {
        assert_eq!(seconds(os("0.5")), Some(Duration::from_millis(500)));
        assert_eq!(seconds(os(".1")), Some(Duration::from_millis(100)));
        assert_eq!(seconds(os("2")), Some(Duration::from_secs(2)));
        for odd in ["", ".", "1.2.3", "1s", "-1", "inf", "1e2"] {
            assert_eq!(seconds(os(odd)), None, "{odd}");
        }
    }

    #[test]
    fn stop_cuts_a_pause_short() {
        let stop = Arc::new(Stop::default());
        let other = Arc::clone(&stop);
        let waiter = thread::spawn(move || other.pause(Duration::from_secs(600)));
        stop.stop();
        assert!(!waiter.join().unwrap());
        assert!(!stop.live());
        assert!(!stop.pause(Duration::from_secs(600)));
    }

    #[test]
    fn resume_ids_are_uuids() {
        assert!(uuid(b"0123abcd-0000-4000-8000-ABCDEF012345"));
        for odd in [
            "",
            "0123abcd-0000-4000-8000-ABCDEF01234",
            "0123abcd-0000-4000-8000-ABCDEF012345-0",
            "g123abcd-0000-4000-8000-abcdef012345",
        ] {
            assert!(!uuid(odd.as_bytes()), "{odd}");
        }
    }

    #[test]
    fn trust_polls_do_not_spend_the_prompt_budget() {
        // (polls, pauses) after a run over `script`; `None` past its end is Waiting.
        let run = |script: &[Poll], pause_ok: bool| {
            let (mut polls, mut pauses) = (0, 0);
            let mut next = script.iter();
            let done = budgeted(
                3,
                || {
                    polls += 1;
                    match next.next() {
                        Some(Poll::Lost) => Poll::Lost,
                        Some(Poll::Trust) => Poll::Trust,
                        Some(Poll::Ready) => Poll::Ready,
                        Some(Poll::Waiting) | None => Poll::Waiting,
                    }
                },
                || {
                    pauses += 1;
                    pause_ok
                },
            );
            (done, polls, pauses)
        };
        use Poll::*;
        // A trust wait far longer than the budget still ends in delivery.
        let mut long = vec![Waiting, Waiting];
        long.extend((0..20).map(|_| Trust));
        long.push(Ready);
        assert_eq!(run(&long, true), (true, 23, 22));
        // Without trust, the third waiting poll ends the wait.
        assert_eq!(run(&[], true), (false, 3, 3));
        assert_eq!(run(&[Waiting, Waiting, Ready], true), (true, 3, 2));
        assert_eq!(run(&[Trust, Lost], true), (false, 2, 1));
        // A stop during any pause, trust included, ends it at once.
        assert_eq!(run(&[Trust], false), (false, 1, 1));
    }

    #[test]
    fn contains_matches_bytes() {
        assert!(contains("a ❯ Continue b".as_bytes(), "❯ Continue"));
        assert!(!contains(b"Remote", "Remote Control"));
    }
}
