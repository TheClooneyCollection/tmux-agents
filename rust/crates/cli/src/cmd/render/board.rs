//! The renderer's board mode (`LIST_BOARD=1`), ported from
//! `bin/tmux-agents-list.awk`. A `BOARD_HINT` wins over the board, as in
//! the awk.

use crate::units::Outcome;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::process::ExitCode;
use ta_core::board::render::{hint, render, Options};
use ta_core::list::timefmt::number;

pub fn run(args: &[OsString]) -> Outcome {
    let env = |key: &str| {
        std::env::var_os(key)
            .unwrap_or_default()
            .as_bytes()
            .to_vec()
    };
    let on = |key: &str| env(key) == b"1";
    // awk reads extra arguments as input files, and the chip rule would
    // consume every record before the board saw it; leave both to the awk.
    if !args.is_empty() || on("LIST_CHIP") {
        return None;
    }
    // Die on a closed pipe as awk does.
    // SAFETY: the process is single-threaded here and SIG_DFL is a valid
    // disposition, so replacing the SIGPIPE handler has no preconditions.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let opts = Options {
        now: number(&env("LIST_NOW")),
        color: on("BOARD_COLOR"),
        spin: on("BOARD_SPIN"),
        show_done: on("BOARD_SHOW_DONE"),
        all: on("BOARD_ALL"),
        picker: on("BOARD_PICKER"),
        selected: env("BOARD_SELECTED"),
        view: env("BOARD_VIEW"),
    };
    let mut input = Vec::new();
    if let Err(err) = std::io::stdin().lock().read_to_end(&mut input) {
        eprintln!("tmux-agents-rs: render: {err}");
        return Some(ExitCode::from(2));
    }
    let board_hint = env("BOARD_HINT");
    let out = if board_hint.is_empty() {
        render(&input, &opts)
    } else {
        hint(&board_hint, &env("BOARD_COLUMNS"), &opts)
    };
    let mut stdout = std::io::stdout().lock();
    if let Err(err) = stdout.write_all(&out).and_then(|()| stdout.flush()) {
        eprintln!("tmux-agents-rs: render: {err}");
        return Some(ExitCode::from(2));
    }
    Some(ExitCode::SUCCESS)
}
