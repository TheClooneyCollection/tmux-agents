//! The units the launcher runs as child processes.
use super::*;

/// `agents_module UNIT`.
pub(in crate::cmd::agents) fn command(unit: &str) -> Command {
    crate::adapters::module::agents_module(unit)
}
