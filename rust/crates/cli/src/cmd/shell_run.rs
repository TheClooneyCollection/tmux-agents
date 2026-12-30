mod record;

use super::shell::{fail, tmux, LOCK};
use crate::units::Outcome;
use record::finish;
pub(super) use record::Record;
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Read, Write},
    os::unix::{
        ffi::OsStrExt,
        process::{CommandExt, ExitStatusExt},
    },
    path::Path,
    process::{self, Command, ExitCode},
    sync::atomic::{AtomicI32, Ordering},
};
use ta_core::ids::valid_command_id;
use ta_tmux::{
    cmd::Tmux,
    panes::{Error, Result},
};

pub(super) static SIGNAL: AtomicI32 = AtomicI32::new(0);
extern "C" fn caught(sig: i32) {
    SIGNAL.store(sig, Ordering::Relaxed);
}
pub(super) fn traps(on: bool) {
    for sig in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
        // The handler only stores the signal number. Exec resets caught signals.
        let handler = if on {
            caught as *const () as libc::sighandler_t
        } else {
            libc::SIG_DFL
        };
        unsafe {
            libc::signal(sig, handler);
        }
    }
}
extern "C" fn interrupt(_: i32) {}
fn execute(shell: &OsStr, raw: &[u8]) -> i32 {
    // A caught INT becomes default on exec, unlike SIG_IGN.
    unsafe {
        libc::signal(libc::SIGINT, interrupt as *const () as libc::sighandler_t);
    }
    let result = Command::new(shell)
        .arg("-lc")
        .arg(OsStr::from_bytes(raw))
        .status();
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_DFL);
    }
    match result {
        Ok(s) => s.code().unwrap_or_else(|| 128 + s.signal().unwrap_or(0)),
        Err(e) => {
            eprintln!("{e}");
            if e.kind() == io::ErrorKind::NotFound {
                127
            } else {
                126
            }
        }
    }
}
pub fn run(args: &[OsString]) -> Outcome {
    let [id, shell, secs, dir, ..] = args else {
        return Some(ExitCode::FAILURE);
    };
    let id = id.to_str().unwrap_or_default();
    if !valid_command_id(id) {
        return Some(ExitCode::FAILURE);
    }
    let dir = Path::new(dir);
    let mut raw = fs::read(dir.join(format!("{id}.command"))).unwrap_or_else(|e| {
        eprintln!("cat: {}/{id}.command: {e}", dir.display());
        vec![]
    });
    raw.retain(|&b| b != 0);
    let code = execute(shell, &raw);
    let status = if code == 0 {
        "ok".to_owned()
    } else {
        format!("failed {code}")
    };
    let Ok(pane) = env::var("TMUX_PANE") else {
        return Some(ExitCode::FAILURE);
    };
    if let Ok(t) = Tmux::from_env() {
        let mut cmd = t.command();
        cmd.args(["set-option", "-p", "-t", &pane, "@shell_status", &status]);
        cmd.args([";", "set-option", "-p", "-t", &pane, "@shell_exit_code"]);
        let _ = cmd.arg(code.to_string()).status();
    }
    if let Err(e) = finish(dir, id, &status, code) {
        eprintln!("{e}")
    }
    println!("\n[{status}]");
    if code == 0 && !keep(&secs.to_string_lossy()) {
        return Some(ExitCode::SUCCESS);
    }
    crate::trace::record("shell-run", true);
    let e = Command::new(shell).arg("-l").exec();
    eprintln!("{e}");
    Some(ExitCode::from(126))
}
fn keep(initial: &str) -> bool {
    let old = Command::new("stty")
        .arg("-g")
        .stdin(process::Stdio::inherit())
        .output()
        .map(|o| o.stdout)
        .unwrap_or_default();
    let _ = Command::new("stty")
        .args([
            "-icanon", "-echo", "-isig", "-ixon", "min", "1", "time", "0",
        ])
        .status();
    traps(true);
    let mut seconds = initial.parse::<i64>().unwrap_or(0);
    let mut remaining = initial.to_owned();
    let mut key = false;
    while seconds > 0 && SIGNAL.load(Ordering::Relaxed) == 0 {
        print!("\rClosing in {remaining} seconds. Press any key to keep this shell. ");
        let _ = io::stdout().flush();
        let mut fd = libc::pollfd {
            fd: 0,
            events: libc::POLLIN,
            revents: 0,
        };
        // poll borrows a single initialized descriptor for at most one second.
        if unsafe { libc::poll(&mut fd, 1, 1000) } > 0 && io::stdin().read_exact(&mut [0]).is_ok() {
            key = true;
            break;
        }
        seconds -= 1;
        remaining = seconds.to_string();
    }
    let _ = Command::new("stty")
        .arg(String::from_utf8_lossy(&old).trim())
        .status();
    traps(false);
    if key {
        println!()
    }
    key
}

#[derive(Default)]
pub(super) struct Setup<'a> {
    pub dir: &'a str,
    pub origin: &'a str,
    pub shell: &'a str,
    pub session: String,
    pub owner: String,
    pub secs: String,
    pub name: String,
    pub pane: String,
    pub gate: String,
    pub record: Record,
}
impl Setup<'_> {
    pub fn install(&self) -> Result<()> {
        let mut cmd = Tmux::from_env().map_err(fail)?.command();
        let p = &self.pane;
        cmd.args(["set-option", "-p", "-t", p, "@shell", "1"]);
        let mut set = |key: &str, value: &OsStr| {
            cmd.args([";", "set-option", "-p", "-t", p, key]).arg(value);
        };
        let cleared="@agent_id @state @peers @activity @started @worked @turns @turn_start @perm_since @msg_waiting_since";
        for k in cleared.split_whitespace() {
            set(k, "".as_ref());
        }
        let plain = self.record.id.is_empty();
        set("@parent", self.owner.as_ref());
        set("@member", "0".as_ref());
        set("@agent", self.name.as_ref());
        set("@tracked", "0".as_ref());
        set("@shell_origin_window", self.origin.as_ref());
        set("@shell_command_id", self.record.id.as_ref());
        set("@shell_command", &self.record.display);
        set("@shell_status", if plain { "" } else { "running" }.as_ref());
        set("@shell_exit_code", "".as_ref());
        cmd.args([";", "set-option", "-w", "-t", p, "remain-on-exit", "off"]);
        if plain {
            cmd.args([
                ";", "wait-for", "-S", &self.gate, ";", "wait-for", "-U", LOCK,
            ]);
        }
        if SIGNAL.load(Ordering::Relaxed) != 0 || !cmd.status().map_err(fail)?.success() {
            return Err(Error::Fail);
        }
        if !plain {
            {
                let _lock = self.record.publish().map_err(fail)?;
                tmux(&["wait-for", "-S", &self.gate])?;
            }
            tmux(&["wait-for", "-U", LOCK])?;
        }
        Ok(())
    }
}
