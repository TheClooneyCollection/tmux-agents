//! `tmux-agents-rs __unit migrate-turns`: `migrate_turn_state` on the current tmux
//! server, for `install.sh` once `bin/lib.sh` is gone (M151 T97w2).
use crate::{
    adapters::{self, sessions_dir, Real},
    units::Outcome,
};
use std::{
    ffi::{OsStr, OsString},
    os::unix::ffi::OsStrExt,
    process::ExitCode,
};
use ta_store::identity;
use ta_tmux::cmd::Tmux;

pub fn run(args: &[OsString]) -> Outcome {
    if !args.is_empty() {
        return None;
    }
    let tmux = Tmux::from_env_or_plain();
    Some(match turn_state(&tmux) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    })
}

/// Settle old turn rows once per server; the work unit records each state.
pub(crate) fn turn_state(t: &Tmux) -> std::io::Result<()> {
    identity::migrate_turn_state(&mut Real(t), &sessions_dir(), &mut |pane, state| {
        let _ = adapters::work(&[
            OsStr::from_bytes(pane),
            "state".as_ref(),
            state.as_ref(),
            "".as_ref(),
        ]);
    })
}
