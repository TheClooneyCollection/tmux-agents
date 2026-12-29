pub mod create;
pub mod parse;
pub mod resume;

use crate::units::Outcome;
use std::ffi::OsString;

pub fn run(args: &[OsString]) -> Outcome {
    if args
        .iter()
        .take_while(|s| *s != "--")
        .any(|s| s == "--resume" || s == "--resume-id")
    {
        resume::run(args)
    } else {
        create::run(args)
    }
}
