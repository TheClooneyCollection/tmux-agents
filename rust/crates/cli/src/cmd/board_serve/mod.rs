pub mod http;
pub mod views;

use crate::units::Outcome;
use std::ffi::OsString;

pub fn run(args: &[OsString]) -> Outcome {
    http::run(args)
}
