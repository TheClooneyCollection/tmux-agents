//! The production [`Notes`]: tmux on `TMUX`'s server or the default one,
//! the identity records, the environment's state root and stdout.

use crate::adapters::{sessions_dir, Native, Real};
use std::{
    env,
    ffi::OsStr,
    io::{self, Write},
    process::Stdio,
};
use ta_store::{identity, notes, paths::Paths};
use ta_tmux::{
    cmd::Tmux,
    panes::{self, Env, Panes},
    ports::{Code, Notes},
};

const PROGRAM: &str = "tmux-notes";

pub(super) struct Live;

fn die(message: &str) -> u8 {
    eprintln!("{PROGRAM}: {message}");
    1
}

/// A failed identity step: its message, then the OS error code (255 when
/// there is none) as the exit status.
fn failed(e: &io::Error) -> u8 {
    eprintln!("{e}");
    e.raw_os_error().map_or(255, |c| c as u8)
}

impl Notes for Live {
    fn out(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut out = io::stdout().lock();
        let printed = out.write_all(bytes).and_then(|()| out.flush());
        if let Err(e) = &printed {
            if e.kind() == io::ErrorKind::BrokenPipe {
                // SAFETY: restoring the default action and raising it ends
                // the process as SIGPIPE would when the reader closed.
                unsafe {
                    libc::signal(libc::SIGPIPE, libc::SIG_DFL);
                    libc::raise(libc::SIGPIPE);
                }
            }
        }
        printed
    }
    fn err(&mut self, text: &str) {
        eprint!("{text}");
    }
    fn pane_id(&self) -> Option<Vec<u8>> {
        let pane = env::var_os("TMUX_PANE").unwrap_or_default();
        let tmux = env::var_os("TMUX").unwrap_or_default();
        if pane.is_empty() || tmux.is_empty() {
            return None;
        }
        let output = ta_tmux::cmd::command()
            .args([OsStr::new("display-message"), "-p".as_ref(), "-t".as_ref()])
            .arg(&pane)
            .arg("#{@agent_id}")
            .stdin(Stdio::inherit())
            .stderr(Stdio::null())
            .output();
        output.ok().filter(|o| o.status.success()).map(|o| o.stdout)
    }
    fn identity(&mut self, from: &str) -> Code<String> {
        let tmux = Tmux::from_env_or_plain();
        tmux.require_tmux().map_err(|m| die(&m))?;
        let dir = sessions_dir();
        identity::ensure_agent_ids(&mut Real(&tmux), &dir, None).map_err(|e| failed(&e))?;
        let mut p = Panes::new(&tmux, Native(PROGRAM), Env::from_env(PROGRAM, from));
        let refused = |e: panes::Error| match e {
            panes::Error::Die(m) => die(&m),
            panes::Error::Fail => 1,
        };
        let pane = p.self_pane("").map_err(refused)?;
        p.require_agent_pane(&pane).map_err(refused)?;
        match identity::ensure_agent_id(&mut Real(&tmux), &dir, pane.as_bytes(), "", false) {
            Ok(Some(id)) => Ok(id),
            Ok(None) => Err(1),
            Err(e) => Err(failed(&e)),
        }
    }
    fn paths(&self) -> Paths {
        Paths::from_env()
    }
    fn now(&self) -> f64 {
        notes::now()
    }
}
