use super::record::Edits;
use std::collections::HashMap;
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

pub fn validate(a: &mut Args, mut resolve: impl FnMut(&str) -> Result<String>) -> Result<()> {
    check_options(a)?;
    check_edits(&mut a.edits, &mut resolve)?;
    check_arguments(a)
}

/// `--from`, `--doc`, `--remove-doc`, `--notify` and the field edits.
pub fn general_option(a: &mut Args<'_>, opt: &str, value: &str) -> Result<()> {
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
fn check_arguments(a: &Args<'_>) -> Result<()> {
    let command = a.command;
    if command == "add" && a.args[0].is_empty() {
        return Err("title must not be empty".into());
    }
    // Send reads omitted text from stdin and checks it afterwards.
    if matches!(command, "log" | "done") && a.args[1].is_empty() {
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
