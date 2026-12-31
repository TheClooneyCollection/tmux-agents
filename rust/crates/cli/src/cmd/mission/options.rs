use super::{
    cli::{self, Args, Error, Result},
    dispatch, store,
};
use crate::cmd::arguments::flag;
use clap::{Arg, ArgAction, ArgMatches, Command};
const HELP: &str = r#"Statuses: design, plan-ready, active, needs-decision, ready-to-push, done.
Log kinds: spawn, status, report, request, note, progress, decision, decision-request, needs-decision, handoff, done.
Logging a decision moves needs-decision to active and prints the status change.
Send starts or replaces an interface, delivers a request, or starts a sub-mission at the helper limit.
Send preserves multi-line text; omit TEXT or use - to read stdin (not a terminal).
Empty text is rejected. Stored goals flatten tab/LF/CR to spaces; delivered briefs stay unchanged.
Limit: @tmux_agents_interface_limit (default 5). --from-parent records the parent branch tip; otherwise use the project base branch (default main).
Send --base BRANCH overrides the project base for this dispatch; with --from-parent it changes only the landing target.
Send --landing cannot be combined with --from-parent.
Send --landing (automatic for ready-to-push) reuses or replaces the interface regardless of the helper limit.
Sub-missions use M<root>-<n> IDs and a title from the first non-empty task line.
Show includes helpers N/LIMIT. Send spawn failures remain marked needs-decision.
TSV columns: id, status, owner, title, branch, worktree, created, updated.
Put --from and all options before -- when a title/text starts with --.
A busy .lock is retried for two seconds, then refused; remove a stale lock only after verifying no writer remains."#;
fn option(key: &'static str) -> Arg {
    Arg::new(key)
        .long(&key[2..])
        .value_name(match key {
            "--from" => "ME",
            "--doc" | "--remove-doc" | "--worktree" => "PATH",
            "--title" | "--goal" => "TEXT",
            "--branch" | "--base" => "BRANCH",
            "--notify" => "PEER",
            "--owner" => "NAME",
            "--log" => "N",
            "--task" => "TID",
            "--needs" => "TID,...",
            "--kind" => "KIND",
            "--status" => "STATUS",
            "--size" => "SIZE",
            _ => "VALUE",
        })
        .action(ArgAction::Append)
        .allow_hyphen_values(true)
}
fn switch(key: &'static str) -> Arg {
    flag(&key[2..], "").id(key)
}
fn required(name: &'static str) -> Arg {
    Arg::new(name).required(true)
}
fn group(name: &'static str) -> Command {
    Command::new(name)
        .subcommand_required(true)
        .disable_help_subcommand(true)
}
fn description(name: &str) -> &'static str {
    match name {
        "add" => "Create a record",
        "set" => "Update fields or linked documents",
        "done" => "Mark work complete",
        "log" => "Append an entry to the mission log",
        "send" => "Send a brief or start an interface",
        "show" => "Show mission details and recent log entries",
        "list" => "List records",
        "import" => "Import tasks from a directory",
        "claim" => "Claim a task for an agent",
        "release" => "Release a claimed task",
        _ => "",
    }
}
fn action(name: &'static str) -> Command {
    Command::new(name)
        .about(description(name))
        .args_override_self(true)
        .arg(option("--from"))
}
fn tasks() -> Command {
    let base = |name| action(name).arg(required("ID"));
    let finish = |name| base(name).arg(required("TID")).arg(Arg::new("TEXT"));
    group("task")
        .about("Manage mission tasks")
        .subcommand(
            base("add")
                .arg(required("TITLE"))
                .args(["--task", "--needs", "--doc"].map(option))
                .arg(option("--size").value_parser(["S", "M", "L"])),
        )
        .subcommand(base("import").arg(required("DIR")))
        .subcommand(
            base("list")
                .args(["--open", "--claimed", "--done", "--mine", "--tsv"].map(switch))
                .group(clap::ArgGroup::new("filter").args([
                    "--open",
                    "--claimed",
                    "--done",
                    "--mine",
                ])),
        )
        .subcommand(
            base("claim")
                .mut_arg("--from", |a| a.required(true))
                .arg(Arg::new("TID"))
                .arg(switch("--next").conflicts_with("TID")),
        )
        .subcommand(finish("done"))
        .subcommand(finish("release"))
}
pub fn command() -> Command {
    let edit = |name| {
        action(name).args(
            [
                "--owner",
                "--status",
                "--branch",
                "--worktree",
                "--goal",
                "--doc",
            ]
            .map(option),
        )
    };
    let by_id = |name| action(name).arg(required("ID"));
    group("mission")
        .about("Manage project records")
        .after_help(HELP)
        .subcommand(edit("add").arg(required("TITLE")))
        .subcommand(
            edit("set")
                .arg(required("ID"))
                .args(["--title", "--remove-doc", "--notify"].map(option))
                .arg(switch("--notice")),
        )
        .subcommand(by_id("done").arg(required("TEXT")).arg(option("--notify")))
        .subcommand(by_id("log").arg(required("TEXT")).arg(option("--kind")))
        .subcommand(
            by_id("send")
                .arg(Arg::new("TEXT"))
                .arg(option("--base"))
                .args(["--landing", "--from-parent"].map(switch)),
        )
        .subcommand(by_id("show").arg(option("--log")))
        .subcommand(action("list").args(["--all", "--tsv"].map(switch)))
        .subcommand(tasks())
}

// Mission accepts single-dash titles and separate option values only.
// Task also accepts --key=value, but a separate value cannot start with --.
fn normalize(cmd: &Command, words: &[String], task: bool) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut it = words.iter();
    while let Some(w) = it.next() {
        if w == "--" {
            out.push(w.clone());
            out.extend(it.cloned());
            break;
        }
        if matches!(w.as_str(), "-h" | "--help") {
            out.push(w.clone());
            break;
        }
        if !task && w.starts_with("--") && w.contains('=') {
            return Err(format!("unexpected argument '{w}'").into());
        }
        if task && w.starts_with("-h") {
            return Err(Error::Usage(format!("unexpected argument '{w}'\n")));
        }
        if !task && w.starts_with('-') && !w.starts_with("--") {
            out.push(format!("\0{w}"));
            continue;
        }
        out.push(w.clone());
        if cmd
            .get_arguments()
            .any(|a| a.get_id() == w.as_str() && a.get_action().takes_values())
        {
            if let Some(v) = it.next() {
                if task && v.starts_with("--") {
                    break;
                }
                out.push(v.clone());
            }
        }
    }
    Ok(out)
}
pub fn parse(words: &[String]) -> Result<ArgMatches> {
    let cmd = command()
        .bin_name("tmux-agents mission")
        .no_binary_name(true);
    let task = words.first().is_some_and(|w| w == "task");
    if task {
        for w in &words[1..] {
            cli::valid(w, "argument")?;
        }
    }
    let n = if task { 2 } else { 1 };
    let mut path = &cmd;
    for w in words.iter().take(n) {
        if w.starts_with("-h") && w != "-h" || w == "--" {
            return Err(if task {
                Error::Usage(format!("unexpected argument '{w}'\n"))
            } else {
                "unknown mission command".into()
            });
        }
        if let Some(sub) = path.find_subcommand(w) {
            path = sub;
        }
    }
    let mut args = words[..n.min(words.len())].to_vec();
    if words.len() > n {
        args.extend(normalize(path, &words[n..], task)?);
    }
    cmd.try_get_matches_from(args).map_err(|e| {
        if !e.use_stderr() {
            Error::Help(e.to_string())
        } else if task {
            Error::Usage(e.to_string())
        } else {
            Error::Plain(e.to_string())
        }
    })
}

fn collect(m: &ArgMatches) -> (Args<'_>, Vec<(usize, &str, &str)>) {
    let (command, sub) = m.subcommand().unwrap();
    let mut a = Args {
        command,
        ..Default::default()
    };
    let mut values = Vec::new();
    let mut positionals = Vec::new();
    for id in sub.ids() {
        let key = id.as_str();
        if key == "filter" || sub.value_source(key) != Some(clap::parser::ValueSource::CommandLine)
        {
            continue;
        }
        if !key.starts_with("--") {
            positionals.push((
                sub.index_of(key).unwrap(),
                sub.get_one::<String>(key).unwrap().trim_start_matches('\0'),
            ));
        } else if let Ok(Some(v)) = sub.try_get_many::<String>(key) {
            values.extend(
                sub.indices_of(key)
                    .unwrap()
                    .zip(v)
                    .map(|(i, x)| (i, key, x.as_str())),
            );
        } else {
            a.options.insert(key, "1");
        }
    }
    positionals.sort_by_key(|v| v.0);
    a.args = positionals.into_iter().map(|(_, s)| s).collect();
    values.sort_by_key(|v| v.0);
    (a, values)
}
pub fn task(m: &ArgMatches) -> Result<Args<'_>> {
    let (mut a, values) = collect(m);
    for (_, key, v) in values {
        a.options.insert(key, v);
    }
    for key in ["--open", "--claimed", "--done", "--mine"] {
        if a.has(key) {
            a.options.insert("filter", &key[2..]);
        }
    }
    if a.options.get("--from") == Some(&"")
        || matches!(a.command, "done" | "release" | "claim") && a.args.get(1) == Some(&"")
    {
        return Err("empty agent or task ID".into());
    }
    Ok(a)
}
pub fn mission(m: &ArgMatches) -> Result<Args<'_>> {
    let (mut a, values) = collect(m);
    a.options.extend([("--kind", "progress"), ("--log", "5")]);
    for (i, arg) in a.args.iter().enumerate() {
        if a.command != "send" || i != 1 {
            cli::valid(arg, "argument")?;
        }
    }
    for (_, key, v) in values {
        cli::valid(v, key)?;
        match key {
            "--base" if v.is_empty() || v.starts_with('-') || !dispatch::branch(v) => {
                return Err("invalid --base branch".into())
            }
            "--base" | "--kind" | "--log" => {}
            _ => cli::general_option(&mut a, key, v)?,
        }
        a.options.insert(key, v);
    }
    cli::validate(&mut a, store::worktree)?;
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parsed(s: &str) -> Result<ArgMatches> {
        parse(&s.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
    }
    #[test]
    fn ordered_edits_and_literals() {
        command().debug_assert();
        let m = parsed("set M1 --doc a --remove-doc b --doc c --owner -h").unwrap();
        let a = mission(&m).unwrap();
        assert_eq!(a.get("--owner"), "-h");
        assert_eq!(
            a.docs.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
        for (input, title) in [("add -topic", "-topic"), ("add -- --help", "--help")] {
            let m = parsed(input).unwrap();
            assert_eq!(mission(&m).unwrap().args, [title]);
        }
        assert!(parsed("add title --owner=bad").is_err());
    }
    #[test]
    fn task_options_and_status() {
        let m = parsed("task claim M1 --from=me --next").unwrap();
        let a = task(m.subcommand_matches("task").unwrap()).unwrap();
        assert!(a.has("--next"));
        assert_eq!(a.get("--from"), "me");
        for input in [
            "task claim M1 --from me --next T1",
            "task list M1 --open --mine",
            "task add M1 name --size XL",
        ] {
            assert!(matches!(parsed(input), Err(Error::Usage(_))));
        }
    }
}
