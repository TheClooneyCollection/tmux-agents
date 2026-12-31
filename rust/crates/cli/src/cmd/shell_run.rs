mod record;

use super::shell::{fail, tmux, LOCK};
use crate::units::Outcome;
use record::finish;
pub(super) use record::Record;
use rustix::{
    event::{poll, PollFd, PollFlags, Timespec},
    termios::{self, InputModes, LocalModes, OptionalActions, SpecialCodeIndex, Termios},
};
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
    process::{Command, ExitCode},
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
    let mut cmd = Tmux::from_env_or_plain().command();
    cmd.args(["set-option", "-p", "-t", &pane, "@shell_status", &status]);
    cmd.args([";", "set-option", "-p", "-t", &pane, "@shell_exit_code"]);
    let _ = cmd.arg(code.to_string()).status();
    if let Err(e) = finish(dir, id, &status, code) {
        eprintln!("{e}")
    }
    println!("\n[{status}]");
    if code == 0 && !keep(&secs.to_string_lossy()) {
        return Some(ExitCode::SUCCESS);
    }
    let e = Command::new(shell).arg("-l").exec();
    eprintln!("{e}");
    Some(ExitCode::from(126))
}
/// The countdown's terminal mode: `stty -icanon -echo -isig -ixon min 1
/// time 0`. Returns the saved mode, `None` when stdin is not a terminal.
fn raw_keys() -> Option<Termios> {
    let stdin = rustix::stdio::stdin();
    let saved = termios::tcgetattr(stdin).ok()?;
    let mut mode = saved.clone();
    mode.local_modes -= LocalModes::ICANON | LocalModes::ECHO | LocalModes::ISIG;
    mode.input_modes -= InputModes::IXON;
    mode.special_codes[SpecialCodeIndex::VMIN] = 1;
    mode.special_codes[SpecialCodeIndex::VTIME] = 0;
    let _ = termios::tcsetattr(stdin, OptionalActions::Now, &mode);
    Some(saved)
}
fn keep(initial: &str) -> bool {
    let old = raw_keys();
    traps(true);
    let mut seconds = initial.parse::<i64>().unwrap_or(0);
    let mut remaining = initial.to_owned();
    let mut key = false;
    while seconds > 0 && SIGNAL.load(Ordering::Relaxed) == 0 {
        print!("\rClosing in {remaining} seconds. Press any key to keep this shell. ");
        let _ = io::stdout().flush();
        let mut fds = [PollFd::from_borrowed_fd(
            rustix::stdio::stdin(),
            PollFlags::IN,
        )];
        let second = Timespec {
            tv_sec: 1,
            tv_nsec: 0,
        };
        if poll(&mut fds, Some(&second)).is_ok_and(|n| n > 0)
            && io::stdin().read_exact(&mut [0]).is_ok()
        {
            key = true;
            break;
        }
        seconds -= 1;
        remaining = seconds.to_string();
    }
    if let Some(old) = &old {
        let _ = termios::tcsetattr(rustix::stdio::stdin(), OptionalActions::Now, old);
    }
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
        let mut cmd = Tmux::from_env_or_plain().command();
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
