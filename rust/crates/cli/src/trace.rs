use std::{env, fs::OpenOptions, io::Write};

pub fn record(unit: &str, handled: bool) {
    let Some(path) = env::var_os("TMUX_AGENTS_RUST_TRACE") else {
        return;
    };
    let event = if handled { "handled" } else { "fallback" };
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(format!("{unit}\t{event}\n").as_bytes());
    }
}

/// Run another unit's handler in this process and trace it as `dispatch`
/// does, so a suite that reaches the unit without a new process still
/// shows it handled.
pub fn call(unit: &str, run: impl FnOnce() -> crate::units::Outcome) -> crate::units::Outcome {
    let outcome = run();
    record(unit, outcome.is_some());
    outcome
}
