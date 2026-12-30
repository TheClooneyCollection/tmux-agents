mod adapters;
pub mod cmd;
mod self_exe;
mod trace;
mod turn_state;
mod units;

use std::{env, ffi::OsString, process::ExitCode};
use units::UNITS;

/// The suite markers of the checkout this binary was built from.
fn markers() -> Vec<String> {
    let ported = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ported");
    let mut names: Vec<_> = std::path::Path::new(ported)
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
    eprintln!("usage: tmux-agents-rs --version | --units | --names | --ported | UNIT [ARGS...]");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let mut argv = env::args_os();
    let argv0 = argv.next().unwrap_or_default();
    // A command name (a link to this binary) runs its unit directly.
    if let Some(called) = self_exe::called(&argv0) {
        let prefix = called.prefix.iter().map(OsString::from);
        let args: Vec<OsString> = prefix.chain(argv).collect();
        return dispatch(called.unit, &args);
    }
    match argv.next().as_deref().and_then(|s| s.to_str()) {
        Some("--version") => println!("{}", version()),
        Some("--units") => {
            for unit in UNITS {
                if unit.public {
                    println!("{}", unit.name);
                }
            }
        }
        Some("--names") => {
            for name in self_exe::names() {
                println!("{name}");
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
    trace::call(unit.name, || (unit.run)(args)).unwrap_or_else(|| {
        let reason = if args.iter().any(|arg| arg.to_str().is_none()) {
            "argument is not valid UTF-8"
        } else {
            "invalid arguments or unsupported input"
        };
        eprintln!("tmux-agents-rs: {}: {reason}", unit.name);
        ExitCode::from(2)
    })
}

#[test]
fn invalid_text_arguments_are_final() {
    use std::os::unix::ffi::OsStringExt;
    let unit = UNITS.iter().find(|u| u.name == "connect").unwrap();
    assert_eq!(
        dispatch(unit, &[OsString::from_vec(vec![255])]),
        ExitCode::from(2)
    );
}
