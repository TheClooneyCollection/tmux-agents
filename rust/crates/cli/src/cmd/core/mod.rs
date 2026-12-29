pub mod mailbox;
pub mod registry;

use crate::units::Outcome;
use std::ffi::OsString;

pub fn run(args: &[OsString]) -> Outcome {
    match args.first().and_then(|s| s.to_str()) {
        Some("publish" | "import" | "mail" | "retain" | "delivered") => mailbox::run(args),
        _ => registry::run(args),
    }
}
