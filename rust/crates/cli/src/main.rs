mod adapters;
pub mod cmd;
mod fallback;
mod trace;
mod turn_state;
mod units;

use std::{env, ffi::OsString, process::ExitCode};
use units::{Legacy, UNITS};

fn markers() -> Vec<String> {
    let mut names: Vec<_> = fallback::bin_dir()
        .join("../rust/ported")
        .read_dir()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|file| file.path().is_file())
        .filter_map(|file| file.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    names
}

fn version() -> &'static str {
    include_str!("../../../../CHANGELOG.md")
        .lines()
        .find_map(|line| line.strip_prefix("## v")?.split_whitespace().next())
        .unwrap_or("unknown")
}

fn usage() -> ExitCode {
    eprintln!("usage: tmux-agents-rs --version | --units | --ported | UNIT [ARGS...]");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let mut argv = env::args_os().skip(1);
    match argv.next().as_deref().and_then(|s| s.to_str()) {
        Some("--version") => println!("{}", version()),
        Some("--units") => {
            for unit in UNITS {
                if !matches!(unit.legacy, Legacy::Internal) {
                    println!("{}", unit.name);
                }
            }
        }
        Some("--ported") => {
            for marker in markers() {
                println!("{marker}");
            }
        }
        Some(name) => {
            let Some(unit) = UNITS.iter().find(|u| u.name == name) else {
                return usage();
            };
            let args: Vec<OsString> = argv.collect();
            return dispatch(unit, &args);
        }
        None => return usage(),
    }
    ExitCode::SUCCESS
}

fn dispatch(unit: &units::Unit, args: &[OsString]) -> ExitCode {
    let result = (unit.run)(args);
    trace::record(unit.name, result.is_some());
    result.unwrap_or_else(|| fallback::exec(unit, args, &fallback::bin_dir()))
}
