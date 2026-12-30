use crate::units::Outcome;
use std::ffi::OsString;

/// Declines until the notes digest is ported (M151 T97f).
pub fn run(_args: &[OsString]) -> Outcome {
    None
}
