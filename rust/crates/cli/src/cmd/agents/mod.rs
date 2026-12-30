pub mod chip;
pub mod picker;

use crate::units::Outcome;
use std::ffi::OsString;

pub fn run(args: &[OsString]) -> Outcome {
    let mode = args.first().and_then(|s| s.to_str());
    // The launcher runs `require_python3` for these modes before any other work.
    let python = matches!(
        mode,
        Some("attach" | "run" | "list" | "mcp" | "board" | "--list" | "--status" | "--chip")
    );
    if python {
        if let Err(e) = crate::adapters::require_python3() {
            return crate::cmd::peers::Adapter("tmux-agents").finish(Err(e));
        }
    }
    match mode {
        None
        | Some(
            "--client" | "--select" | "--scope" | "--mode" | "--initial-list" | "--list" | "--view"
            | "--preview-loop" | "--preview-info" | "--command-info" | "--closed-info"
            | "--dismiss" | "--toggle" | "--toggle-scope",
        ) => picker::run(args),
        _ => chip::run(args),
    }
}
