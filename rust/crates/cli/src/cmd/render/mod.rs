pub mod board;
pub mod rows;
pub mod small;

use crate::units::Outcome;
use std::ffi::OsString;

pub fn run(args: &[OsString]) -> Outcome {
    let enabled = |key| std::env::var(key).as_deref() == Ok("1");
    // The awk checks a board hint before every mode.
    if !std::env::var_os("BOARD_HINT")
        .unwrap_or_default()
        .is_empty()
    {
        board::run(args)
    } else if enabled("LIST_PREVIEW") {
        small::run(args)
    } else if enabled("LIST_BOARD") {
        board::run(args)
    } else if enabled("LIST_CHIP") {
        small::run(args)
    } else {
        rows::run(args)
    }
}
