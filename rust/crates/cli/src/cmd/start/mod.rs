pub mod launch;
pub mod plan;

use crate::units::Outcome;
use std::ffi::OsString;

pub fn run(args: &[OsString]) -> Outcome {
    launch::run(args)
}
