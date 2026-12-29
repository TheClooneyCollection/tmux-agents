//! The `bin/tmux-spawn` option checks after parsing, in bash order.

use super::{die, lossy, unknown_agent, Args, Exit, InputError, Stdin};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use ta_core::roles::canon;

pub(super) fn check(
    a: &mut Args,
    known: impl Fn(&OsStr) -> bool,
    read_file: impl FnOnce(&OsStr) -> Result<Vec<u8>, InputError>,
) -> Result<(), Exit> {
    if !a.agent.is_empty() && a.role.is_empty() && !known(&a.agent) {
        return die(unknown_agent(&a.agent));
    }
    let old = a.resuming() || a.list_closed;
    if !a.role.is_empty() {
        if old || a.here {
            return die("--role is only for new agents");
        }
        let role = canon(&lossy(&a.role)).map_err(Exit::Die)?;
        if role == "main" {
            return die("main is started by the user, not spawned");
        }
        a.role = role.into();
    }
    let file = !a.message_file.is_empty();
    if (!a.mission.is_empty() || a.open) && old {
        return die("--mission and --open are only for new agents");
    }
    if file && a.task_arg_given {
        return die("--message-file conflicts with positional task text");
    }
    if file && old {
        return die("--message-file is only for a new sub agent");
    }
    if file {
        a.task = OsString::from_vec(read_file(&a.message_file).map_err(Exit::Input)?);
    }
    later_checks(a)?;
    a.stdin = match (file || old, a.task_arg_given) {
        (true, _) => Stdin::Ignore,
        (false, true) => Stdin::RejectData,
        (false, false) => Stdin::Read,
    };
    Ok(())
}

fn later_checks(a: &Args) -> Result<(), Exit> {
    let resuming = a.resuming();
    let here_task = a.task_arg_given || !a.message_file.is_empty() || !a.for_name.is_empty();
    let rules = [
        (
            a.list_closed && a.agent_args_given,
            "--list-closed does not start an agent and cannot take agent arguments",
        ),
        (
            resuming && a.member,
            "--resume restores membership from its record; --member is only for new agents",
        ),
        (
            !a.resume.is_empty() && !a.resume_id.is_empty(),
            "choose --resume or --resume-id",
        ),
        (
            a.here && !resuming,
            "--here requires --resume or --resume-id",
        ),
        (
            a.here && !(a.from.is_empty() && a.parent.is_empty()),
            "--here cannot be combined with --from or --parent",
        ),
        (
            a.here && here_task,
            "--here only resumes a conversation; it cannot take a task, --for or --message-file",
        ),
        (
            resuming && (a.name_given || a.exact),
            "--resume keeps its recorded name; --name and --exact are only for new sub agents",
        ),
        (a.exact && !a.name_given, "--exact requires --name"),
    ];
    first(&rules)?;
    first(&split_rules(a))
}

fn first(rules: &[(bool, &'static str)]) -> Result<(), Exit> {
    match rules.iter().find(|(bad, _)| *bad) {
        Some((_, text)) => die(*text),
        None => Ok(()),
    }
}

fn split_rules(a: &Args) -> [(bool, &'static str); 4] {
    let resuming = a.resuming();
    let size_ok = matches!(
        a.split_size.as_bytes(),
        [b'1'..=b'9', b'%'] | [b'1'..=b'9', b'0'..=b'9', b'%']
    );
    [
        (
            a.split_options && a.split_target.is_empty(),
            "--right, --below and --size require --split",
        ),
        (
            resuming && !a.split_target.is_empty(),
            "--resume reopens hidden; --split is only for new sub agents",
        ),
        (
            a.here && !a.split_target.is_empty(),
            "--here cannot be combined with --split",
        ),
        (!size_ok, "--size must be a percentage from 1% to 99%"),
    ]
}
