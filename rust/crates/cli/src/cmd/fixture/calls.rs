//! The work and registry steps for shell suites.
use crate::{adapters, adapters::native, units::Outcome};
use std::{ffi::OsString, os::unix::ffi::OsStrExt, path::Path, process::ExitCode};
use ta_store::registry as reg;

/// `_agent_work PANE OP [VALUE] [NOW] [IDENTITY] [KIND]`.
pub(super) fn work(args: &[OsString]) -> Outcome {
    let arg = |i: usize| args.get(i).map_or(&b""[..], |a| a.as_bytes());
    let action = crate::cmd::work::Action {
        op: arg(1),
        value: arg(2),
        now: arg(3),
        identity: arg(4),
        kind: arg(5),
        quiet: false,
    };
    let done = crate::cmd::work::apply(arg(0), &action);
    Some(done.map_or_else(ExitCode::from, |()| ExitCode::SUCCESS))
}

/// `registry set|unset PANE OPTION [VALUE]...`, `registry get PANE KEY...`
/// and `registry sync [ROOT]`.
pub(super) fn registry(action: &str, args: &[&str]) -> adapters::Status {
    let live = &mut native::Live::server();
    let root = adapters::registry_root();
    let owned = |a: &[&str]| a.iter().map(|&v| v.to_owned()).collect::<Vec<_>>();
    let done = match (action, args) {
        ("set" | "unset", [pane, changes @ ..]) => {
            reg::set(&root, live, pane, &owned(changes), action == "unset")
        }
        ("get", [pane, keys @ ..]) => reg::values(&root, live, pane, keys).map(|values| {
            if let Some(values) = values {
                outln!("{}", values.join("\t"));
            }
        }),
        ("sync", []) => reg::sync(&root, live),
        ("sync", [root]) => reg::sync(Path::new(root), live),
        _ => return Err(2),
    };
    done.map_err(|e| {
        native::registry_error(e);
        1
    })
}
