//! `tmux-agents-notes-digest.sh`: the independent, identity-scoped observer
//! that pastes one idle digest of unread quiet notes. Never depends on the
//! status chip.
use crate::{self_exe::self_exe, units::Outcome};
use std::{
    ffi::OsString,
    io,
    os::unix::process::CommandExt,
    process::{ExitCode, Stdio},
    thread,
    time::Duration,
};
use ta_core::ids::valid_agent_id;
use ta_store::{
    lock,
    notes::{self, Note},
    paths::Paths,
};
use ta_tmux::{deliver as pane, options};

/// `check_digest` found nothing left to observe.
const GONE: u8 = 10;
const FORMAT: &str = "#{pane_dead}|#{@tracked}|#{@shell}|#{@state}|#{@perm_since}|#{@asking}|\
#{@explicit_needs_you}|#{@notes_idle_since}|#{@notes_digest_at}|#{@notes_digest_sent_at}";

pub fn run(args: &[OsString]) -> Outcome {
    use super::arguments::messaging as cli;
    // Internal invocations consume only the first mode and identity.
    let [mode, id, ..] = args else {
        return Some(ExitCode::FAILURE);
    };
    let Some(key) = mode.to_str().and_then(|m| m.strip_prefix("--")) else {
        return Some(ExitCode::FAILURE);
    };
    if key.contains('=') || !valid_agent_id(id.to_str().unwrap_or_default()) {
        return Some(ExitCode::FAILURE);
    }
    let Ok(m) = cli::digest()
        .no_binary_name(true)
        .try_get_matches_from(&args[..2])
    else {
        return Some(ExitCode::FAILURE);
    };
    let identity = cli::last(&m, key);
    let Some(secs) = interval() else {
        return Some(ExitCode::SUCCESS);
    };
    let code = match key {
        "start" => start(identity),
        "watch" => watch(identity, secs),
        "once" => match check(identity, secs) {
            0 | GONE => 0,
            _ => 1,
        },
        _ => watch_locked(identity, secs),
    };
    Some(ExitCode::from(code))
}

/// `notes_digest_secs`: digits only and above zero, or the digest is off.
fn interval() -> Option<u64> {
    let mut settings = options::settings(None);
    let raw = options::get(
        &mut settings,
        "TMUX_AGENTS_NOTES_DIGEST_SECS",
        "@tmux_agents_notes_digest_secs",
        "300",
    );
    let digits = raw.to_str().and_then(number)?;
    (digits > 0).then(|| u64::try_from(digits).unwrap_or(u64::MAX))
}

/// Digits only, compared numerically as bash's `10#` arithmetic does.
fn number(text: &str) -> Option<u128> {
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| text.parse().unwrap_or(u128::MAX))
}

/// `find_pane_by_id`: the first pane holding `id`, empty when none.
pub(crate) fn find_pane(id: &str) -> String {
    if !valid_agent_id(id) {
        return String::new();
    }
    let panes = ta_tmux::cmd::command()
        .args(["list-panes", "-a", "-F", "#{pane_id} #{@agent_id}"])
        .output();
    let panes = panes.map(|o| o.stdout).unwrap_or_default();
    let panes = String::from_utf8_lossy(&panes);
    let mut rows = panes.lines().map(|line| line.split_whitespace());
    let row = rows.find_map(|mut w| {
        let pane = w.next()?;
        (w.next() == Some(id)).then(|| pane.to_owned())
    });
    row.unwrap_or_default()
}

/// `notes_snapshot` after the store's own message on failure.
fn snapshot(identity: &str) -> notes::Result<Vec<Note>> {
    notes::unread(&Paths::from_env(), identity, "0").inspect_err(|e| {
        if let Some(message) = e.message() {
            eprintln!("{message}");
        }
    })
}

/// `--start`: detach one observer when the receiver has unread notes.
/// A failed snapshot leaves the JSON reader with nothing: Perl's 255.
fn start(identity: &str) -> u8 {
    let paths = Paths::from_env();
    if !notes::notes_dir(&paths).join(identity).is_dir() {
        return 0;
    }
    match snapshot(identity) {
        Err(_) => return 255,
        Ok(found) if found.is_empty() => return 0,
        Ok(_) => (),
    }
    if !find_pane(identity).is_empty() {
        detach(identity);
    }
    0
}

/// A detached child must not inherit tmux-ask's identity or receiver locks
/// or caller pipes. The receiver lock in `--watch` elects one observer.
fn detach(identity: &str) {
    let mut cmd = ta_core::exe::own("tmux-agents-notes-digest.sh");
    cmd.args(["--watch", identity])
        .env_remove("TMUX_ASK_IDENTITY_LOCKED")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: only fork, _exit, setsid and fcntl run between fork and exec,
    // all async-signal-safe. The middle child exits at once, so the observer
    // is reparented, and descriptors 3 to 255 close on exec as Perl closed them.
    unsafe {
        cmd.pre_exec(|| {
            match libc::fork() {
                -1 => return Err(io::Error::last_os_error()),
                0 => (),
                _ => libc::_exit(0),
            }
            libc::setsid();
            for fd in 3..256 {
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            }
            Ok(())
        });
    }
    if let Ok(mut child) = cmd.spawn() {
        let _ = child.wait();
    }
}

/// `--watch`: hold `.digest-ID.lock` without waiting, then observe.
fn watch(identity: &str, secs: u64) -> u8 {
    let path = notes::notes_dir(&Paths::from_env()).join(format!(".digest-{identity}.lock"));
    match lock::with_lock(&path, false) {
        Ok(_held) => watch_locked(identity, secs),
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => 75,
        Err(e) => {
            eprintln!("{e}");
            255
        }
    }
}

extern "C" fn quit(_: libc::c_int) {
    // SAFETY: _exit is async-signal-safe; `trap 'exit 0' TERM INT HUP`.
    unsafe { libc::_exit(0) }
}

fn watch_locked(identity: &str, secs: u64) -> u8 {
    let handler = quit as extern "C" fn(libc::c_int) as libc::sighandler_t;
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // SAFETY: the handler only calls _exit.
        unsafe { libc::signal(signal, handler) };
    }
    let step = Duration::from_secs(secs.min(30));
    loop {
        if check(identity, secs) == GONE {
            return 0;
        }
        thread::sleep(step);
    }
}

/// One `tmux display-message` of the receiver pane, split as `read -r` does.
struct Marks {
    state: String,
    attention: bool,
    idle: String,
    at: String,
    sent: String,
}

/// `None` for a dead, shell or untracked pane, or a failed query.
fn marks(pane: &str) -> Option<Marks> {
    let out = ta_tmux::cmd::command()
        .args(["display-message", "-p", "-t", pane, FORMAT])
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.split('\n').next().unwrap_or_default();
    let mut fields = line.splitn(10, '|').map(str::to_owned);
    let mut next = || fields.next().unwrap_or_default();
    let (dead, tracked, shell, state) = (next(), next(), next(), next());
    if dead == "1" || shell == "1" || tracked != "1" {
        return None;
    }
    let attention = [next(), next(), next()].iter().any(|f| !f.is_empty());
    Some(Marks {
        state,
        attention,
        idle: next(),
        at: next(),
        sent: next(),
    })
}

/// `user_busy`: copy mode, or a client typed into the pane recently.
fn user_busy(pane: &str) -> bool {
    if pane::in_mode(pane) {
        return true;
    }
    let mut settings = options::settings(None);
    let idle = options::get(
        &mut settings,
        "TMUX_ASK_IDLE_SECS",
        "@tmux_agents_ask_idle_secs",
        "8",
    );
    pane::typing(pane, numify(&idle.to_string_lossy()))
}

fn numify(text: &str) -> f64 {
    text.trim().parse().unwrap_or_default()
}

/// `check_digest`: `GONE` when nothing is left to observe, else 0.
fn check(identity: &str, secs: u64) -> u8 {
    let pane = find_pane(identity);
    if pane.is_empty() {
        return GONE;
    }
    let Some(m) = marks(&pane) else { return GONE };
    if snapshot(identity).map_or(true, |found| found.is_empty()) {
        return GONE;
    }
    if !matches!(m.state.as_str(), "idle" | "done") || m.attention || user_busy(&pane) {
        return 0;
    }
    let now = u128::try_from(pane::now()).unwrap_or_default();
    let idle = idle_since(&pane, &m, now);
    if now.saturating_sub(idle) < u128::from(secs) {
        return 0;
    }
    let Ok(found) = snapshot(identity) else {
        return GONE;
    };
    let Some(last) = found.last() else {
        return GONE;
    };
    let watermark = notes::perl_num(last.id);
    let since = if m.at.is_empty() {
        idle.to_string()
    } else {
        m.at.clone()
    };
    let summary = notes::digest(&found, numify(&since), &pane_name(&pane), !m.at.is_empty());
    // The internal sender rechecks readiness under delivery and turn locks. It
    // never queues a digest, and stamps the exact observed batch on success.
    let _ = self_exe("tmux-ask")
        .args(["--notes-digest", &pane, identity, &summary, &watermark])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    0
}

/// The idle start: `@notes_idle_since`, else `@state_since`, else now
/// (recorded); a later `@notes_digest_sent_at` wins.
fn idle_since(pane: &str, m: &Marks, now: u128) -> u128 {
    let mut idle = m.idle.clone();
    if idle.is_empty() {
        idle = pane::option(pane, "@state_since");
    }
    let idle = number(&idle).unwrap_or_else(|| {
        let _ = ta_tmux::cmd::command()
            .args(["set-option", "-p", "-t", pane, "@notes_idle_since"])
            .arg(now.to_string())
            .status();
        now
    });
    match number(&m.sent) {
        Some(sent) if sent > idle => sent,
        _ => idle,
    }
}

/// `pane_name`: the pane's `@agent`, empty when tmux fails.
fn pane_name(pane: &str) -> String {
    let out = ta_tmux::cmd::command()
        .args(["display-message", "-p", "-t", pane, "#{@agent}"])
        .stderr(Stdio::null())
        .output();
    let out = out.map(|o| o.stdout).unwrap_or_default();
    String::from_utf8_lossy(&out).trim_end_matches('\n').into()
}
