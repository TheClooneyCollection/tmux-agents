//! Live pane checks for the durable queue. Never cache the shell bit across a paste.
use crate::options;
use std::{
    env,
    ffi::OsStr,
    io::{self, Write},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::Path,
    process::{Command, ExitCode, Stdio},
    sync::atomic::{AtomicI32, Ordering::Relaxed},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use ta_core::launch::shell_quote;
use ta_store::{lock, paths::Paths};

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub fn text(command: &mut Command) -> String {
    output(command.stderr(Stdio::inherit()))
}

fn output(command: &mut Command) -> String {
    command
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim_end_matches('\n')
                .to_string()
        })
        .unwrap_or_default()
}

pub fn ok(command: &mut Command) -> bool {
    command.status().is_ok_and(|s| s.success())
}

fn query(args: &[&str]) -> String {
    output(Command::new("tmux").args(args))
}

pub fn option(p: &str, key: &str) -> String {
    query(&["show-options", "-pqv", "-t", p, key])
}

pub fn in_mode(p: &str) -> bool {
    query(&["display-message", "-p", "-t", p, "#{pane_in_mode}"]) == "1"
}

pub fn typing(p: &str, window: f64) -> bool {
    let clients = query(&["list-clients", "-F", "#{pane_id} #{client_activity}"]);
    let time = now();
    clients.lines().any(|line| {
        let mut parts = line.split_whitespace();
        parts.next() == Some(p)
            && (time as f64
                - parts
                    .next()
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or_default())
                < window
    })
}

pub fn toast(ms: &str, message: &str) {
    for c in query(&["list-clients", "-F", "#{client_name}"]).split_whitespace() {
        ok(Command::new("tmux").args(["display-message", "-c", c, "-d", ms, message]));
    }
}

pub fn cancel(p: &str, idle: u64) {
    query(&["send-keys", "-t", p, "-X", "cancel"]);
    toast(
        "5000",
        &format!("tmux-ask: {p} was left in copy mode for {idle}s; closed it to deliver a message"),
    );
}

pub fn agent(p: &str) -> bool {
    if option(p, "@shell") != "1" {
        return true;
    }
    let name = query(&["display-message", "-p", "-t", p, "#{@agent}"]);
    let label = if name.is_empty() { p } else { &name };
    eprintln!("tmux-ask: {label} is a shell, not an agent");
    false
}

fn load(buf: &str, body: &[u8]) -> bool {
    let Ok(mut child) = Command::new("tmux")
        .args(["load-buffer", "-b", buf, "-"])
        .stdin(Stdio::piped())
        .spawn()
    else {
        return false;
    };
    let written = child.stdin.take().unwrap().write_all(body);
    child.wait().is_ok_and(|s| s.success()) && written.is_ok()
}

pub fn paste(p: &str, path: &Path, delay: &str) -> bool {
    let Ok(mut body) = std::fs::read(path) else {
        return false;
    };
    body.retain(|b| *b != 0);
    while body.last() == Some(&b'\n') {
        body.pop();
    }
    let buf = format!(
        "tmux-ask-{}-{}",
        std::process::id(),
        p.trim_start_matches('%')
    );
    if interrupted() || !agent(p) || !load(&buf, &body) {
        return false;
    }
    if interrupted() || !agent(p) {
        ok(Command::new("tmux").args(["delete-buffer", "-b", &buf]));
        return false;
    }
    if !ok(Command::new("tmux").args(["paste-buffer", "-p", "-d", "-b", &buf, "-t", p])) {
        return false;
    }
    ok(Command::new("sleep").arg(delay));
    !interrupted() && agent(p) && ok(Command::new("tmux").args(["send-keys", "-t", p, "Enter"]))
}

// Keep the server-side worker independent of the sender's lock and environment.
pub fn start(bin: &Path, p: &str, file: &Path) -> bool {
    let mut cmd = Vec::new();
    for key in [
        "TMUX_ASK_IDLE_SECS",
        "TMUX_ASK_QUEUE_SECS",
        "TMUX_ASK_COPY_IDLE_SECS",
        "TMUX_ASK_ENTER_DELAY",
    ] {
        if let Ok(value) = env::var(key) {
            if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                cmd.extend_from_slice(format!("{key}='{value}' ").as_bytes());
            }
        }
    }
    let Some(home) = state_home() else {
        return false;
    };
    let mut set = Command::new("tmux");
    set.args(["set-option", "-pq", "-t", p, "@tmux_agents_mailbox_home"]);
    ok(set.arg(OsStr::from_bytes(&home)).stderr(Stdio::null()));
    let mut xdg = b"XDG_STATE_HOME=".to_vec();
    xdg.extend_from_slice(&home);
    let mut ask = bin.as_os_str().as_bytes().to_vec();
    ask.extend_from_slice(b"/tmux-ask");
    let words: [&[u8]; 8] = [
        b"env",
        b"-u",
        b"TMUX_ASK_IDENTITY_LOCKED",
        &xdg,
        &ask,
        b"--deliver",
        p.as_bytes(),
        file.as_os_str().as_bytes(),
    ];
    for word in words {
        cmd.extend_from_slice(&shell_quote(word));
        cmd.push(b' ');
    }
    ok(Command::new("tmux").args(["run-shell".as_ref(), "-b".as_ref(), OsStr::from_bytes(&cmd)]))
}

/// `${XDG_STATE_HOME:-$HOME/.local/state}`; `None` where `set -u` stops.
fn state_home() -> Option<Vec<u8>> {
    match env::var_os("XDG_STATE_HOME") {
        Some(xdg) if !xdg.is_empty() => Some(xdg.into_vec()),
        _ => {
            let mut home = env::var_os("HOME")?.into_vec();
            home.extend_from_slice(b"/.local/state");
            Some(home)
        }
    }
}

/// `$(...)` text: stdout without trailing newlines.
pub fn trim(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.trim_end_matches('\n').to_owned()
}

pub struct Settings {
    pub queue: String,
    pub root: String,
    pub delay: String,
    pub threshold: i64,
    pub limit: u64,
    pub idle: f64,
}

/// The ask settings, `message_queue_dir` and `mailbox_root`. An MCP
/// wrapper, or a named agent outside tmux, reads no tmux options.
pub fn settings() -> Settings {
    let set = |k| env::var_os(k).is_some_and(|v| !v.is_empty());
    let direct = set("TMUX_AGENTS_SOCK") || (!set("TMUX") && set("TMUX_AGENTS_NAME"));
    let mut options = ta_core::settings::Settings::new(|| match direct {
        true => Vec::new(),
        false => options::show_options(None),
    });
    let mut get = |var: &str, key: &str, default: &str| {
        let value = options.get(env::var_os(var).as_deref(), key, default);
        value.to_string_lossy().into_owned()
    };
    let delay = get(
        "TMUX_ASK_ENTER_DELAY",
        "@tmux_agents_ask_enter_delay",
        "0.5",
    );
    let threshold = get("TMUX_ASK_QUEUE_SECS", "@tmux_agents_ask_queue_secs", "1800");
    let limit = get(
        "TMUX_ASK_COPY_IDLE_SECS",
        "@tmux_agents_ask_copy_idle_secs",
        "300",
    );
    let idle = get("TMUX_ASK_IDLE_SECS", "@tmux_agents_ask_idle_secs", "8");
    let paths = Paths::from_env();
    let text = |p: std::path::PathBuf| p.to_string_lossy().into_owned();
    Settings {
        queue: text(paths.message_queue_dir()),
        root: text(paths.mailbox_root()),
        delay,
        threshold: threshold.parse().unwrap_or(i64::MAX),
        limit: limit.parse().unwrap_or_default(),
        idle: idle.parse().unwrap_or_default(),
    }
}

/// `with_lock "$(message_queue_dir)/.pane-${1#%}.lock" "$here/tmux-ask"
/// --attempt PANE PATH [1]`: the attempt's status; a held lock is 75.
pub fn attempt(bin: &Path, p: &str, path: &str, kick: bool) -> bool {
    let number = p.strip_prefix('%').unwrap_or(p);
    let lock = Paths::from_env()
        .message_queue_dir()
        .join(format!(".pane-{number}.lock"));
    let mut held = match lock::with_lock(&lock, false) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => return false,
        Err(e) => {
            let text = e.to_string();
            let reason = text.split(" (os error").next().unwrap_or_default();
            eprintln!("{}: {reason}", lock.display());
            return false;
        }
    };
    let mut cmd = Command::new(bin.join("tmux-ask"));
    cmd.args(["--attempt", p, path])
        .env_remove("TMUX_AGENTS_RUST_SCRIPT")
        .env_remove("TMUX_AGENTS_RUST_DIR");
    if kick {
        cmd.arg("1");
    }
    let Ok(mut child) = cmd.spawn() else {
        return false;
    };
    // Perl wrote its PID, which the exec kept: the attempt's.
    let _ = held
        .set_len(0)
        .and_then(|()| writeln!(held, "{}", child.id()));
    child.wait().is_ok_and(|s| s.success())
}

pub fn poll(bin: &Path, cfg: &Settings, p: &str, path: &str) {
    let mut idle = 0;
    let file = Path::new(path);
    while file.is_file() || file.with_extension("sending").is_file() {
        if interrupted() || attempt(bin, p, path, false) || interrupted() {
            return;
        }
        if in_mode(p) && !typing(p, cfg.idle) {
            idle += 2
        } else {
            idle = 0
        }
        if cfg.limit > 0 && idle >= cfg.limit {
            cancel(p, idle);
            idle = 0;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// `pane_alive PANE && [ "$(pane_agent_id PANE)" = ID ]`.
pub fn matches_id(p: &str, id: &str) -> bool {
    let mut list = Command::new("tmux");
    list.args(["list-panes", "-a", "-F", "#{pane_id}"]);
    let Ok(out) = list.stderr(Stdio::inherit()).output() else {
        return false;
    };
    let alive = out.status.success() && trim(&out.stdout).split('\n').any(|line| line == p);
    let mut get = Command::new("tmux");
    get.args(["display-message", "-p", "-t", p, "#{@agent_id}"]);
    alive && output(get.stderr(Stdio::null())) == id
}

// Defer termination until the caller has released any claimed body.
static SIGNAL: AtomicI32 = AtomicI32::new(0);
extern "C" fn remember(sig: i32) {
    SIGNAL.store(sig, Relaxed);
}
pub fn watch_signals() {
    for sig in [libc::SIGINT, libc::SIGTERM] {
        // SAFETY: standalone CLI process, handler only stores a lock-free atomic.
        unsafe {
            libc::signal(sig, remember as *const () as libc::sighandler_t);
        }
    }
}
pub fn interrupted() -> bool {
    SIGNAL.load(Relaxed) != 0
}
pub fn exit_status(success: bool) -> ExitCode {
    match SIGNAL.load(Relaxed) {
        0 => ExitCode::from(u8::from(!success)),
        sig => ExitCode::from(128 + sig as u8),
    }
}
