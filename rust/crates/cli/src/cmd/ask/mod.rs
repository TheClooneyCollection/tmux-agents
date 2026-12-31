pub mod deliver;
pub mod parse;
pub mod pending;
pub mod send;

use crate::units::Outcome;
use std::ffi::OsString;

pub fn run(args: &[OsString]) -> Outcome {
    match args.first().and_then(|s| s.to_str()) {
        Some("--kick" | "--deliver" | "--attempt") => deliver::run(args),
        Some("--pending" | "--retry" | "--retry-locked") => pending::run(args),
        _ => send::run(args),
    }
}
