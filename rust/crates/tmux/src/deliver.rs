//! Live pane checks for the durable queue. Never cache the shell bit across a paste.
use std::{
    env,
    io::Write,
    path::Path,
    process::{Command, ExitCode, Stdio},
    sync::atomic::{AtomicI32, Ordering::Relaxed},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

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
    let mut envs = String::new();
    for key in [
        "TMUX_ASK_IDLE_SECS",
        "TMUX_ASK_QUEUE_SECS",
        "TMUX_ASK_COPY_IDLE_SECS",
        "TMUX_ASK_ENTER_DELAY",
    ] {
        if let Ok(value) = std::env::var(key) {
            if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                envs.push_str(&format!("{key}='{value}' "));
            }
        }
    }
    ok(Command::new("/bin/bash").arg("-c").arg(r#"
        home="${XDG_STATE_HOME:-$HOME/.local/state}"
        tmux set-option -pq -t "$1" @tmux_agents_mailbox_home "$home" 2>/dev/null || true
        printf -v cmd '%q ' env -u TMUX_ASK_IDENTITY_LOCKED "XDG_STATE_HOME=$home" "$0/tmux-ask" --deliver "$1" "$2"
        tmux run-shell -b "$3$cmd"
    "#).arg(bin).arg(p).arg(file).arg(envs))
}

// Use the existing registry, setting and lock adapters until their cutover.
pub fn lib(bin: &Path, script: &str) -> Command {
    let mut c = Command::new("/bin/bash");
    c.arg("-c")
        .arg(format!(
            "set -euo pipefail; here=${{0%/*}}; . \"$here/lib.sh\"; {script}"
        ))
        .arg(bin.join("tmux-ask"))
        .env_remove("TMUX_AGENTS_RUST_SCRIPT")
        .env_remove("TMUX_AGENTS_RUST_DIR");
    c
}

pub struct Settings {
    pub queue: String,
    pub root: String,
    pub delay: String,
    pub threshold: i64,
    pub limit: u64,
    pub idle: f64,
}

pub fn settings(bin: &Path) -> Option<Settings> {
    let result = text(&mut lib(
        bin,
        r#"
        if [ -n "${TMUX_AGENTS_SOCK:-}" ] || { [ -z "${TMUX:-}" ] && [ -n "${TMUX_AGENTS_NAME:-}" ]; }; then
            _TMUX_SETTINGS_LOADED=1
            _TMUX_SETTING_KEYS=() _TMUX_SETTING_VALUES=()
        fi
        settings_get delay TMUX_ASK_ENTER_DELAY @tmux_agents_ask_enter_delay 0.5
        settings_get threshold TMUX_ASK_QUEUE_SECS @tmux_agents_ask_queue_secs 1800
        settings_get limit TMUX_ASK_COPY_IDLE_SECS @tmux_agents_ask_copy_idle_secs 300
        settings_get idle TMUX_ASK_IDLE_SECS @tmux_agents_ask_idle_secs 8
        printf '%s\0' "$(message_queue_dir)" "$(mailbox_root)" "$delay" "$threshold" "$limit" "$idle"
    "#,
    ));
    let mut parts = result.split('\0');
    Some(Settings {
        queue: parts.next()?.into(),
        root: parts.next()?.into(),
        delay: parts.next()?.into(),
        threshold: parts.next()?.parse().unwrap_or(i64::MAX),
        limit: parts.next()?.parse().unwrap_or_default(),
        idle: parts.next()?.parse().unwrap_or_default(),
    })
}

pub fn waiting(bin: &Path, p: &str, stamp: &str) {
    ok(lib(
        bin,
        r#"
        previous=none
        if [ -n "$2" ]; then previous="$(agent_get "$1" @msg_waiting_since 2>/dev/null || true)"; fi
        agent_set_wait "$1" message "$2" 2>/dev/null || true
        if [ -z "$previous" ]; then "$here/tmux-agents" --chip-layout on >/dev/null 2>&1 || true; fi
    "#,
    )
    .args([p, stamp]));
}

pub fn attempt(bin: &Path, p: &str, path: &str, kick: bool) -> bool {
    let mut cmd = lib(
        bin,
        r#"with_lock "$(message_queue_dir)/.pane-${1#%}.lock" "$here/tmux-ask" --attempt "$@""#,
    );
    cmd.args([p, path]);
    if kick {
        cmd.arg("1");
    }
    ok(&mut cmd)
}

pub fn initialize(bin: &Path, args: &[&str]) -> Option<ExitCode> {
    let mode = args[0];
    let p = args[1];
    if mode == "--kick" {
        let home = option(p, "@tmux_agents_mailbox_home");
        if !home.is_empty() {
            env::set_var("XDG_STATE_HOME", home);
        }
    }
    if env::var("TMUX_ASK_IDENTITY_LOCKED").as_deref() != Ok("1") {
        let mut init = lib(
            bin,
            r#"ensure_agent_ids; migrate_turn_state
            if [ "$1" = --attempt ]; then agent_identity_lock shared env TMUX_ASK_IDENTITY_LOCKED=1 "$here/tmux-ask" "$@"; fi"#,
        );
        let status = init
            .args(args)
            .status()
            .map_or(1, |s| s.code().unwrap_or(1));
        if mode == "--attempt" || status != 0 {
            return Some(ExitCode::from(status as u8));
        }
    }
    None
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

pub fn matches_id(bin: &Path, p: &str, id: &str) -> bool {
    ok(lib(
        bin,
        r#"pane_alive "$1" && [ "$(agent_get "$1" @agent_id)" = "$2" ]"#,
    )
    .args([p, id]))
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
