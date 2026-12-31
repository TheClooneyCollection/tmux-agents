//! `tmux-agents migrate [--dry-run]`: convert this user's state to format 2
//! (`ta_store::state_migrate`), with each root's `chain_legacy` snapshot
//! saved as the named profile `legacy-ROOT`.
use crate::cmd::spawn::parse::Legacy;
use crate::units::Outcome;
use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
    time::{SystemTime, UNIX_EPOCH},
};
use ta_core::ids::valid_agent_id;
use ta_store::{paths::Paths, sessions, state_migrate};

pub fn command() -> clap::Command {
    clap::Command::new("migrate")
        .about("Convert the state files to the 4.0 formats, after a backup")
        .args_override_self(true)
        .arg(super::arguments::flag(
            "dry-run",
            "Print what would change and write nothing",
        ))
}

pub fn run(args: &[OsString]) -> Outcome {
    let m = match super::arguments::strict(command().bin_name("tmux-agents migrate"), args) {
        Ok(m) => m,
        Err(code) => return Some(code),
    };
    let roots = roots();
    let (legacy, mut notes) = legacy(&roots.base);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
        .to_string();
    let result = state_migrate::run(&roots, &legacy, m.get_flag("dry-run"), &stamp);
    let (lines, code) = match result {
        Ok(lines) => (lines, ExitCode::SUCCESS),
        Err(lines) => (lines, ExitCode::FAILURE),
    };
    notes.extend(lines);
    for line in notes {
        println!("{line}");
    }
    Some(code)
}

fn roots() -> state_migrate::Roots {
    let paths = Paths::from_env();
    let home = PathBuf::from(env::var_os("HOME").unwrap_or_default());
    let config = env::var_os("XDG_CONFIG_HOME")
        .filter(|s| !s.is_empty())
        .map_or_else(|| home.join(".config"), PathBuf::from);
    let queue = paths.message_queue_dir();
    state_migrate::Roots {
        base: paths.base().to_owned(),
        config: config.join("tmux-agents"),
        queue: queue.parent().map_or(queue.clone(), Path::to_owned),
    }
}

/// Every root's `chain_legacy` snapshot, from each server's session records,
/// and a line for each that does not decode.
fn legacy(base: &Path) -> (Vec<state_migrate::Legacy>, Vec<String>) {
    let (mut found, mut notes) = (Vec::new(), Vec::new());
    let servers = fs::read_dir(base).into_iter().flatten().flatten();
    for sessions_dir in servers.map(|e| e.path().join("sessions")) {
        let records = fs::read_dir(&sessions_dir).into_iter().flatten().flatten();
        for name in records.filter_map(|e| e.file_name().into_string().ok()) {
            if !valid_agent_id(&name) {
                continue;
            }
            let record = sessions::read(&sessions_dir, name.as_bytes()).unwrap_or_default();
            let Some(encoded) = record
                .get(b"chain_legacy".as_slice())
                .filter(|v| !v.is_empty())
            else {
                continue;
            };
            match Legacy::decode(encoded) {
                Ok(snapshot) => found.push(state_migrate::Legacy {
                    name: Legacy::profile_name(&name),
                    rows: snapshot.profile_rows(),
                }),
                Err(e) => notes.push(format!("chain_legacy of {name} left as is: {e}")),
            }
        }
    }
    (found, notes)
}
