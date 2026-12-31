//! The board renderer's options from the environment, as the awk read them
//! (`LIST_NOW`, `BOARD_COLOR`, `BOARD_SPIN`, ...). Callers set the fields
//! they pass explicitly and render with [`ta_core::board::render`].

use std::os::unix::ffi::OsStrExt;
use ta_core::board::render::Options;
use ta_core::list::timefmt::number;

fn env(key: &str) -> Vec<u8> {
    std::env::var_os(key)
        .unwrap_or_default()
        .as_bytes()
        .to_vec()
}

/// [`Options`] from this process's environment.
pub fn options() -> Options {
    let on = |key: &str| env(key) == b"1";
    Options {
        now: number(&env("LIST_NOW")),
        color: on("BOARD_COLOR"),
        spin: on("BOARD_SPIN"),
        show_done: on("BOARD_SHOW_DONE"),
        all: on("BOARD_ALL"),
        picker: on("BOARD_PICKER"),
        selected: env("BOARD_SELECTED"),
        view: env("BOARD_VIEW"),
    }
}
