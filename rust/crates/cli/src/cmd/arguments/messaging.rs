use super::flag;
use clap::{builder::OsStringValueParser, Arg, ArgMatches, Command};
use std::{
    ffi::{OsStr, OsString},
    process::ExitCode,
};

fn opt(name: &'static str) -> Arg {
    let (value, help) = match name {
        "mission" => ("ID", "Log against this mission"),
        "message-file" => ("PATH", "Read the message from a regular file"),
        "agent-id" => ("ID", "Identify the agent"),
        "request-id" => ("ID", "Deprecated, ignored"),
        "summary" => ("TEXT", "Retain the full message and send a summary"),
        "name" => ("NAME", "Name the new agent"),
        "role" => ("ROLE", "Use a configured role"),
        "resume" => ("NAME", "Resume a closed agent"),
        "resume-id" => ("ID", "Resume an exact identity"),
        "parent" => ("NAME", "Set the parent on resume"),
        "for" => ("OWNER", "Start an agent for another owner"),
        "split" => ("PANE", "Open in a visible split"),
        "size" => ("N%", "Set the new pane share"),
        "as" => ("NAME", "Name the calling pane"),
        "pane" => ("PANE", "Select the reporting pane"),
        "perm" => ("on|off", "Update permission attention"),
        "codex-notify" => ("JSON", "Record a Codex notification"),
        "since" => ("10m|2h", "Filter by note age"),
        "to" => ("NAME", "Retry messages for one receiver"),
        _ => ("ID", "Select the observed identity"),
    };
    Arg::new(name)
        .long(name)
        .value_name(value)
        .help(help)
        .allow_hyphen_values(true)
}
fn base(name: &'static str, about: &'static str) -> Command {
    Command::new(name)
        .version(crate::version::text())
        .about(about)
        .args_override_self(true)
        .arg(super::from())
}
pub fn notes() -> Command {
    base("tmux-notes", "Read quiet notes")
        .mut_arg("from", |a| a.value_parser(OsStringValueParser::new()))
        .arg(
            opt("since")
                .action(clap::ArgAction::Append)
                .value_name("10m|2h")
                .value_parser(OsStringValueParser::new()),
        )
        .arg(flag("all", "Include read notes"))
        .arg(flag("count", "Count unread notes"))
        .arg(flag("keep-unread", "Leave notes unread"))
}
pub fn read() -> Command {
    Command::new("tmux-read")
        .version(crate::version::text())
        .about("Read a retained message")
        .arg(Arg::new("ID").required(true))
}
pub fn peek() -> Command {
    base("tmux-peek", "Read a peer's last lines (default 40)")
        .arg(Arg::new("NAME").required(true))
        .arg(Arg::new("LINES"))
}
fn strict(name: &'static str, about: &'static str) -> Command {
    base(name, about).mut_arg("from", |a| {
        a.value_parser(clap::builder::NonEmptyStringValueParser::new())
            .action(clap::ArgAction::Append)
    })
}
pub fn dismiss() -> Command {
    strict("tmux-dismiss", "Close an agent subtree")
        .arg(flag("keep-children", "Leave descendants running"))
        .arg(flag("done", "Close your own pane"))
        .arg(Arg::new("NAME"))
}
pub fn rename() -> Command {
    strict("tmux-rename", "Rename an agent")
        .arg(flag("exact", "Use the given name verbatim"))
        .arg(Arg::new("NAME"))
        .arg(Arg::new("NEW"))
}
pub fn connect() -> Command {
    base("tmux-connect", "Connect to another pane")
        .arg(opt("as"))
        .arg(flag("all", "Show every window"))
        .arg(flag("popup", "Wait before exiting"))
        .arg(flag("list", "List available panes"))
        .arg(Arg::new("TARGET").num_args(0..))
}
pub fn disconnect() -> Command {
    base("tmux-disconnect", "Remove peer links").arg(Arg::new("TARGET").num_args(0..))
}
pub fn last<'a>(m: &'a ArgMatches, key: &str) -> &'a str {
    m.get_many::<String>(key)
        .and_then(|mut v| v.next_back())
        .map_or("", String::as_str)
}

// These commands take separate values, including literal "--". Reject clap's
// extra spellings only in option position, never inside an option value.
pub(super) fn width(cmd: &Command, word: &OsStr) -> usize {
    let Some(name) = word.to_str().and_then(|s| s.strip_prefix("--")) else {
        return 1;
    };
    1 + usize::from(
        cmd.get_arguments()
            .any(|a| a.get_long() == Some(name) && a.get_action().takes_values()),
    )
}
pub(super) fn invalid(word: &OsStr) -> bool {
    let s = word.to_string_lossy();
    matches!(&*s, "-" | "--")
        || (s.starts_with("-h") && s != "-h")
        || (s.starts_with("--") && s.contains('='))
}
pub fn parse(cmd: Command, args: &[OsString]) -> Result<ArgMatches, ExitCode> {
    let mut rest = args;
    let mut filtered = Vec::new();
    let mut names = 0;
    let limit = match cmd.get_name() {
        "tmux-rename" => 2,
        "tmux-dismiss" => 1,
        _ => 0,
    };
    while let Some(word) = rest.first() {
        if word == "--help" || word == "-h" {
            filtered.extend_from_slice(rest);
            break;
        }
        if invalid(word) {
            eprintln!("error: unexpected argument '{}'", word.to_string_lossy());
            return Err(ExitCode::FAILURE);
        }
        let n = width(&cmd, word).min(rest.len());
        // Empty names leave the current slot available for the next word.
        if !word.is_empty() || names >= limit {
            filtered.extend_from_slice(&rest[..n]);
            if !word.as_encoded_bytes().starts_with(b"-") {
                names += 1
            }
        }
        rest = &rest[n..];
    }
    super::parse(cmd, &filtered)
}

pub fn commands() -> Vec<Command> {
    vec![
        read(),
        peek(),
        notes(),
        digest(),
        connect(),
        disconnect(),
        dismiss(),
        rename(),
        ask()
            .arg(flag("pending", "List queued and undelivered messages"))
            .arg(flag("retry", "Retry undelivered messages"))
            .arg(to()),
        spawn(),
        report(),
    ]
}

fn to() -> Arg {
    opt("to")
        .value_name("NAME")
        .value_parser(clap::builder::NonEmptyStringValueParser::new())
}
pub fn retry() -> Command {
    Command::new("tmux-ask --retry")
        .disable_help_flag(true)
        .arg(to())
}
pub fn ask() -> Command {
    base("tmux-ask", "Send a request, reply or note")
        .args(["request-id", "mission", "summary", "message-file"].map(opt))
        .arg(flag("any", "Allow any target"))
        .arg(flag("reply", "Reply to a request"))
        .arg(flag("notice", "Send a notice"))
        .arg(flag("note", "Send a quiet note"))
        .arg(Arg::new("NAME"))
        .arg(Arg::new("MESSAGE").num_args(0..))
}
pub fn spawn() -> Command {
    base("tmux-spawn", "Start or resume a sub agent")
        .args(
            [
                "name",
                "role",
                "mission",
                "message-file",
                "resume",
                "resume-id",
                "parent",
                "for",
                "split",
                "size",
            ]
            .map(opt),
        )
        .arg(flag("plain", "Suppress the chain warning"))
        .arg(flag("open", "Open the agent for the user"))
        .arg(flag("exact", "Keep the name verbatim"))
        .arg(flag("member", "Start a long-lived member"))
        .arg(flag("here", "Resume in this shell"))
        .arg(flag("list-closed", "List resumable agents"))
        .arg(flag("right", "Split to the right"))
        .arg(flag("below", "Split below"))
        .after_help(
            "After --, pass all remaining arguments to the agent. Bare -- clears saved arguments.",
        )
        .arg(Arg::new("AGENT"))
        .arg(Arg::new("TASK").num_args(0..))
}
pub fn report() -> Command {
    base("tmux-agent-report", "Report progress or a turn event")
        .args(["agent-id", "mission", "pane", "perm", "codex-notify"].map(opt))
        .arg(flag("save-work", "Save work counters"))
        .arg(flag("tool-start", "Mark a tool start"))
        .arg(flag("tool-end", "Mark a tool end"))
        .arg(flag("asking", "Mark a question"))
        .arg(flag("codex-hook", "Consume legacy hook input"))
        .arg(flag("needs-you", "Request user attention"))
        .arg(flag("waiting", "Deprecated progress report"))
        .arg(flag("local", "Deprecated progress report"))
        .arg(flag("local-done", "Deprecated no-op"))
        .arg(flag("turn-start", "Mark a turn start"))
        .arg(flag("turn-end", "Mark a turn end"))
        .arg(Arg::new("TEXT").num_args(0..))
}

mod ordered;
pub use ordered::{ordered, step, Step};
pub fn digest() -> Command {
    Command::new("tmux-agents-notes-digest.sh")
        .about("Observe unread notes for one identity")
        .disable_help_flag(true)
        .args(["start", "watch", "watch-locked", "once"].map(|s| opt(s).value_name("ID")))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn standalone_commands_are_valid() {
        for cmd in commands() {
            cmd.debug_assert()
        }
    }
    #[test]
    fn ordered_options_preserve_hyphen_values_and_bytes() {
        use std::os::unix::ffi::OsStringExt;
        let mut cmd = ordered(spawn());
        for raw in [
            OsString::from("--"),
            OsString::from("--help"),
            OsString::from_vec(vec![0xff]),
        ] {
            let Step::Option(key, Some(value)) = step(&mut cmd, &["--name".into(), raw.clone()])
            else {
                panic!()
            };
            assert_eq!(key, "--name");
            assert_eq!(value, raw);
        }
    }
    #[test]
    fn separate_values_and_typo_suggestions() {
        assert!(parse(connect(), &["--as=name".into()]).is_err());
        let m = parse(
            rename(),
            &[
                "".into(),
                "old".into(),
                "--from".into(),
                "--".into(),
                "new".into(),
            ],
        )
        .unwrap();
        assert_eq!(last(&m, "from"), "--");
        assert_eq!(last(&m, "NEW"), "new");
        for (cmd, typo, expected) in [
            (spawn(), "--mision", "--mission"),
            (ask(), "--summry", "--summary"),
            (report(), "--needs-yo", "--needs-you"),
        ] {
            let error = cmd
                .no_binary_name(true)
                .try_get_matches_from([typo])
                .unwrap_err()
                .to_string();
            assert!(error.contains(expected), "{error}");
        }
    }
}
