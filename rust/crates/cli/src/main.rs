// First, so its `out!` and `outln!` macros reach every module below.
#[macro_use]
mod out;

mod adapters;
pub mod cmd;
mod retired;
mod self_exe;
mod turn_state;
mod units;
mod usage;
mod version;

use std::{env, ffi::OsString, process::ExitCode};
use units::UNITS;

fn usage() -> ExitCode {
    eprintln!(
        "usage: tmux-agents-rs [ARGS...] | __unit UNIT [ARGS...] | --version | -V | --units | --names"
    );
    ExitCode::from(2)
}

/// What the bare binary runs: the `tmux-agents` user CLI, a unit behind the
/// hidden `__unit` word, or one of the install flags.
#[derive(Debug, PartialEq)]
enum Route {
    Flag(&'static str),
    /// The unit and how many leading words selected it.
    Unit(&'static str, usize),
    Usage,
}

fn unit_named(name: &str) -> Option<&'static units::Unit> {
    UNITS.iter().find(|u| u.name == name)
}

fn route(args: &[OsString]) -> Route {
    let first = args.first().and_then(|s| s.to_str());
    match first {
        Some("--version" | "-V") => Route::Flag("--version"),
        Some("--units") => Route::Flag("--units"),
        Some("--names") => Route::Flag("--names"),
        Some(ta_core::exe::UNIT) => match args.get(1).and_then(|s| s.to_str()).and_then(unit_named)
        {
            Some(unit) => Route::Unit(unit.name, 2),
            None => Route::Usage,
        },
        // Lines an older binary left in tmux (`tmux-agents-rs agents
        // --chip-ensure` in status-format) keep running until the next
        // `--chip-layout`. Remove after 4.0 with the bin/ stubs.
        Some(name) if !cmd::agents::is_selector(name) && unit_named(name).is_some() => {
            Route::Unit(unit_named(name).map_or("", |u| u.name), 1)
        }
        _ => Route::Unit("agents", 0),
    }
}

fn main() -> ExitCode {
    retired::check_env();
    let mut argv = env::args_os();
    let argv0 = argv.next().unwrap_or_default();
    // A command name (a link to this binary) runs its unit directly.
    if let Some(called) = self_exe::called(&argv0) {
        let prefix = called.prefix.iter().map(OsString::from);
        let args: Vec<OsString> = prefix.chain(argv).collect();
        return dispatch(called.unit, &args);
    }
    let args: Vec<OsString> = argv.collect();
    match route(&args) {
        Route::Flag("--version") => outln!("{} {}", self_exe::BINARY, version::text()),
        Route::Flag("--units") => {
            for unit in UNITS.iter().filter(|u| u.public) {
                outln!("{}", unit.name);
            }
        }
        Route::Flag(_) => {
            for name in self_exe::names() {
                outln!("{name}");
            }
        }
        Route::Unit(name, skip) => {
            let unit = unit_named(name).expect("routed units exist");
            return dispatch(unit, &args[skip..]);
        }
        Route::Usage => return usage(),
    }
    ExitCode::SUCCESS
}

/// Units that read their arguments before clap sees them.
const HAND_PARSED: [&str; 4] = ["ask", "spawn", "report", "peek"];

/// `tmux-ask --version`: the command name and version, as clap prints them.
fn hand_parsed_version(unit: &units::Unit, args: &[OsString]) -> Option<String> {
    let [flag] = args else { return None };
    if !HAND_PARSED.contains(&unit.name) || !matches!(flag.to_str(), Some("--version" | "-V")) {
        return None;
    }
    let link = units::LINKS
        .iter()
        .find(|l| l.unit == unit.name && l.prefix.is_empty());
    Some(format!(
        "{} {}",
        link.map_or(unit.name, |l| l.name),
        version::text()
    ))
}

fn dispatch(unit: &units::Unit, args: &[OsString]) -> ExitCode {
    usage::record(unit.name);
    if let Some(line) = hand_parsed_version(unit, args) {
        outln!("{line}");
        return ExitCode::SUCCESS;
    }
    // State a newer release migrated is not read or written here.
    let base = ta_store::paths::Paths::from_env();
    if let Some(line) = ta_store::state_version::refusal(base.base()) {
        eprintln!("{line}");
        return ExitCode::FAILURE;
    }
    (unit.run)(args).unwrap_or_else(|| {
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
fn hand_parsed_commands_print_their_version() {
    let unit = |name| UNITS.iter().find(|u| u.name == name).unwrap();
    let args = |a: &[&str]| a.iter().map(OsString::from).collect::<Vec<_>>();
    for (name, command) in [
        ("ask", "tmux-ask"),
        ("spawn", "tmux-spawn"),
        ("report", "tmux-agent-report"),
        ("peek", "tmux-peek"),
    ] {
        for flag in ["--version", "-V"] {
            let line = hand_parsed_version(unit(name), &args(&[flag])).unwrap();
            assert_eq!(line, format!("{command} {}", version::text()));
        }
        assert_eq!(
            hand_parsed_version(unit(name), &args(&["--version", "x"])),
            None
        );
    }
    assert_eq!(hand_parsed_version(unit("connect"), &args(&["-V"])), None);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn route_of(args: &[&str]) -> Route {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        route(&args)
    }

    /// `tmux-agents-rs ARGS` is `tmux-agents ARGS`: the agents unit with
    /// every argument, as the `tmux-agents` link runs it.
    #[test]
    fn the_bare_binary_is_the_user_cli() {
        let link = self_exe::called("tmux-agents".as_ref()).unwrap();
        assert_eq!((link.unit.name, link.prefix.len()), ("agents", 0));
        for args in [
            &["board", "--watch"][..],
            &["mission", "list"],
            &["list"],
            &["status"],
            &["resume"],
            &["run", "x"],
            &["chain"],
            &["start"],
            &["generate", "completion", "bash"],
            &["--client", "c"],
            &["--help"],
            &[],
        ] {
            assert_eq!(route_of(args), Route::Unit("agents", 0), "{args:?}");
        }
    }

    #[test]
    fn units_run_only_behind_the_hidden_word() {
        assert_eq!(route_of(&["__unit", "board"]), Route::Unit("board", 2));
        assert_eq!(
            route_of(&["__unit", "migrate-turns"]),
            Route::Unit("migrate-turns", 2)
        );
        assert_eq!(
            route_of(&["__unit", "mission", "run"]),
            Route::Unit("mission", 2)
        );
        assert_eq!(route_of(&["__unit", "nope"]), Route::Usage);
        assert_eq!(route_of(&["__unit"]), Route::Usage);
        assert_eq!(route_of(&["--names"]), Route::Flag("--names"));
        assert_eq!(route_of(&["-V"]), Route::Flag("--version"));
    }

    #[test]
    fn older_unit_lines_still_run_where_no_command_shadows_them() {
        let chip = route_of(&["agents", "--chip-ensure"]);
        assert_eq!(chip, Route::Unit("agents", 1));
        assert_eq!(route_of(&["startup"]), Route::Unit("startup", 1));
        assert_eq!(route_of(&["nope"]), Route::Unit("agents", 0));
    }
}
