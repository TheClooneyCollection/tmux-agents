use super::record::Edits;
use std::collections::HashMap;
pub const HELP: &str = r#"usage: tmux-agents mission COMMAND [--from ME] [arguments]
  add TITLE [--owner NAME] [--status S] [--branch B] [--worktree W] [--goal TEXT] [--doc PATH]...
  set ID [--title T] [--owner N] [--status S] [--branch B] [--worktree W] [--goal TEXT]
         [--doc PATH|--remove-doc PATH]... [--notify PEER [--notice]]
  done ID TEXT [--notify NAME]
  log ID TEXT [--kind spawn|status|report|request|note|progress|decision|decision-request|needs-decision|handoff|done]
  send ID [TEXT|-] [--from-parent] [--base BRANCH] [--landing]
  show ID [--log N]
  list [--all] [--tsv]
  task add ID TITLE [--task TID] [--needs TID,TID] [--size S|M|L] [--doc PATH]
  task import ID DIR
  task list ID [--open|--claimed|--done|--mine] [--tsv]
  task claim ID [TID|--next] --from ME
  task done ID TID [TEXT] [--from ME]
  task release ID TID [TEXT] [--from ME]
Statuses: design, plan-ready, active, needs-decision, ready-to-push, done.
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
#[derive(Debug)]
pub enum Error {
    Message(String),
    Plain(String),
    Exit(u8),
    Invalid(String, String),
    Help(String),
    Usage(String),
}
impl From<String> for Error {
    fn from(s: String) -> Self {
        Self::Message(s)
    }
}
impl From<&str> for Error {
    fn from(s: &str) -> Self {
        s.to_string().into()
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        e.to_string().into()
    }
}
pub type Result<T> = std::result::Result<T, Error>;
pub fn valid(value: &str, label: &str) -> Result<()> {
    if value.contains(['\t', '\r', '\n']) {
        return Err(Error::Invalid(label.into(), value.into()));
    }
    Ok(())
}
#[derive(Default, Debug)]
pub struct Args<'a> {
    pub command: &'a str,
    pub options: HashMap<&'a str, &'a str>,
    pub args: Vec<&'a str>,
    pub edits: Edits,
    pub docs: Edits,
}
impl Args<'_> {
    pub fn get(&self, k: &str) -> &str {
        self.options.get(k).copied().unwrap_or("")
    }
    pub fn has(&self, k: &str) -> bool {
        self.options.contains_key(k)
    }
}
pub fn parse<'a>(
    words: &'a [String],
    mut resolve: impl FnMut(&str) -> Result<String>,
    mut branch: impl FnMut(&str) -> bool,
) -> Result<Args<'a>> {
    let mut it = words.iter().map(String::as_str);
    let command = it.next().ok_or("mission command required")?;
    let arity = match command {
        "-h" | "--help" => return Err(Error::Help(HELP.into())),
        "add" | "set" | "show" => 1,
        "log" | "done" | "send" => 2,
        "list" => 0,
        _ => return Err("unknown mission command".into()),
    };
    let mut a = Args {
        command,
        ..Args::default()
    };
    a.options.extend([("--kind", "progress"), ("--log", "5")]);
    let mut literal = false;
    while let Some(opt) = it.next() {
        if !literal && matches!(opt, "--help" | "-h") {
            return Err(Error::Help(HELP.into()));
        }
        if literal || !opt.starts_with("--") {
            // Send text is delivered unchanged; only its ID must be one line.
            if command != "send" || a.args.len() != 1 {
                valid(opt, "argument")?;
            }
            a.args.push(opt);
            continue;
        }
        if opt == "--" {
            literal = true;
            continue;
        }
        let (value, general) = option_value(command, opt, &mut it, &mut branch)?;
        if general {
            general_option(&mut a, opt, value)?;
        }
        a.options.insert(opt, value);
    }
    check_options(&a)?;
    check_edits(&mut a.edits, &mut resolve)?;
    check_arguments(&a, arity)?;
    Ok(a)
}
/// The value of an option that applies to one command (or `""` for any),
/// and whether it is one of the general options.
fn option_value<'a>(
    command: &str,
    opt: &str,
    it: &mut impl Iterator<Item = &'a str>,
    branch: &mut impl FnMut(&str) -> bool,
) -> Result<(&'a str, bool)> {
    let required = match opt {
        "--landing" | "--from-parent" | "--base" => "send",
        "--notice" => "set",
        "--all" | "--tsv" => "list",
        "--kind" => "log",
        "--log" => "show",
        "--from" | "--title" | "--owner" | "--status" | "--branch" | "--worktree" | "--goal"
        | "--doc" | "--remove-doc" | "--notify" => "",
        _ => return Err("unknown mission option".into()),
    };
    let value = if matches!(
        opt,
        "--landing" | "--from-parent" | "--notice" | "--all" | "--tsv"
    ) {
        "1"
    } else {
        let v = it
            .next()
            .ok_or_else(|| format!("missing value for {opt}"))?;
        valid(v, opt)?;
        v
    };
    if !required.is_empty() && command != required {
        return Err(format!("{opt} requires {required}").into());
    }
    if opt == "--base" && (value.is_empty() || value.starts_with('-') || !branch(value)) {
        return Err("invalid --base branch".into());
    }
    Ok((value, required.is_empty()))
}
/// `--from`, `--doc`, `--remove-doc`, `--notify` and the field edits.
fn general_option(a: &mut Args<'_>, opt: &str, value: &str) -> Result<()> {
    let command = a.command;
    match opt {
        "--from" => {}
        "--doc" | "--remove-doc" => {
            if command != "set" && !(command == "add" && opt == "--doc") {
                return Err(format!("{opt} requires set").into());
            }
            if value.is_empty() {
                return Err(format!("{opt} needs a path").into());
            }
            a.docs.push((opt.into(), value.into()));
        }
        "--notify" => {
            if !matches!(command, "set" | "done") {
                return Err("--notify requires set or done".into());
            }
            if value.is_empty() {
                return Err("--notify needs a name".into());
            }
            if value.starts_with('-') {
                return Err("--notify needs a peer name, not an option".into());
            }
        }
        _ => {
            if command != "set" && (command != "add" || opt == "--title") {
                return Err(format!("invalid option {opt}").into());
            }
            a.edits.push((opt[2..].into(), value.into()));
        }
    }
    Ok(())
}
/// Option combinations and the `--kind` and `--log` values.
fn check_options(a: &Args<'_>) -> Result<()> {
    let command = a.command;
    if a.has("--landing") && a.has("--from-parent") {
        return Err("--landing cannot be combined with --from-parent".into());
    }
    if a.has("--notice") && !a.has("--notify") {
        return Err("--notice requires --notify".into());
    }
    if command == "set" && a.has("--notify") && !a.has("--status") {
        return Err("--notify requires --status".into());
    }
    if !matches!(
        a.get("--kind"),
        "spawn"
            | "status"
            | "report"
            | "request"
            | "note"
            | "progress"
            | "decision"
            | "decision-request"
            | "needs-decision"
            | "handoff"
            | "done"
    ) {
        return Err("unknown log kind".into());
    }
    if a.get("--log").is_empty() || !a.get("--log").bytes().all(|c| c.is_ascii_digit()) {
        return Err("--log must be a nonnegative integer".into());
    }
    Ok(())
}
/// The argument count and the arguments that must not be empty.
fn check_arguments(a: &Args<'_>, arity: usize) -> Result<()> {
    let command = a.command;
    if a.args.len() != arity && !(command == "send" && a.args.len() == 1) {
        return Err("wrong number of mission arguments".into());
    }
    if command == "add" && a.args[0].is_empty() {
        return Err("title must not be empty".into());
    }
    // Send reads omitted text from stdin and checks it afterwards.
    if arity == 2 && command != "send" && a.args[1].is_empty() {
        return Err("log text must not be empty".into());
    }
    if command == "set" && a.edits.is_empty() && a.docs.is_empty() {
        return Err("set requires at least one field".into());
    }
    Ok(())
}
/// Field checks that run after every option is read.
fn check_edits(edits: &mut Edits, resolve: &mut impl FnMut(&str) -> Result<String>) -> Result<()> {
    for (key, val) in edits {
        match key.as_str() {
            "title" | "owner" if val.is_empty() => {
                return Err(format!("{key} must not be empty").into())
            }
            "worktree" => {
                *val = resolve(val)?;
                valid(val, "--worktree")?
            }
            "status"
                if !matches!(
                    val.as_str(),
                    "design"
                        | "plan-ready"
                        | "active"
                        | "needs-decision"
                        | "ready-to-push"
                        | "done"
                ) =>
            {
                return Err("unknown mission status".into())
            }
            _ => {}
        }
    }
    Ok(())
}
