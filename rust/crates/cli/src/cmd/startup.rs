use crate::units::Outcome;
use std::ffi::OsString;

/// Declines until the startup observer is ported (M151 T97d2).
pub fn run(_args: &[OsString]) -> Outcome {
    None
}
