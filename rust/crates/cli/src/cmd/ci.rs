use crate::units::Outcome;
use std::{
    ffi::OsString,
    process::{Command, ExitCode, Stdio},
};

pub fn command() -> clap::Command {
    clap::Command::new("ci")
        .about("Check the CI runs for a commit")
        .args_override_self(true)
        .arg(super::arguments::flag(
            "watch",
            "Wait for running checks to finish",
        ))
        .arg(clap::Arg::new("REF").help("Commit or branch [default: HEAD]"))
}

pub fn run(args: &[OsString]) -> Outcome {
    let m = match super::arguments::strict(command().bin_name("tmux-agents ci"), args) {
        Ok(m) => m,
        Err(code) => return Some(code),
    };
    let (watch, reference) = (m.get_flag("watch"), super::arguments::value(&m, "REF"));
    match check(
        if reference.is_empty() {
            "HEAD"
        } else {
            reference
        },
        watch,
    ) {
        Ok(code) => Some(code.into()),
        Err(msg) => error(msg),
    }
}
fn error(msg: &str) -> Outcome {
    eprintln!("tmux-agents-ci: {msg}");
    Some(ExitCode::FAILURE)
}
type Result<T> = std::result::Result<T, &'static str>;
fn capture(bin: &str, args: &[&str], error: &'static str) -> Result<String> {
    let out = Command::new(bin)
        .args(args)
        .stdin(Stdio::inherit())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| {
            if bin == "gh" && e.kind() == std::io::ErrorKind::NotFound {
                "gh is required"
            } else {
                error
            }
        })?;
    if !out.status.success() {
        return Err(error);
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .trim_end_matches('\n')
        .to_owned())
}
fn split(s: &str) -> (&str, &str) {
    s.split_once('\t').unwrap_or((s, s))
}
#[derive(Default)]
struct Summary<'a> {
    failure: Option<&'a str>,
    pending: bool,
    passing: usize,
}
impl<'a> Summary<'a> {
    fn row(&mut self, row: &'a str, watch: bool) -> Result<()> {
        let (id, rest) = split(row);
        let (mut state, rest) = split(rest);
        let (mut result, name) = split(rest);
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            return Err("invalid CI run ID");
        }
        let view;
        if watch && state != "completed" {
            let _ = Command::new("gh")
                .args(["run", "watch", id, "--exit-status"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            view = capture(
                "gh",
                &[
                    "run",
                    "view",
                    id,
                    "--json",
                    "status,conclusion",
                    "--jq",
                    "[.status,.conclusion] | @tsv",
                ],
                "cannot read CI result",
            )?;
            (state, result) = split(&view);
        }
        if state != "completed" {
            self.pending = true;
            result = "pending"
        } else if matches!(result, "success" | "skipped" | "neutral") {
            if self.passing >= 5 {
                return Ok(());
            }
            self.passing += 1;
        } else {
            self.failure.get_or_insert(id);
        }
        println!("{name}: {result} ({id})");
        Ok(())
    }
}
fn check(reference: &str, watch: bool) -> Result<u8> {
    let commit = capture(
        "git",
        &["rev-parse", "--verify", &format!("{reference}^{{commit}}")],
        "cannot resolve commit",
    )?;
    let runs = capture(
        "gh",
        &[
            "run",
            "list",
            "--commit",
            &commit,
            "--limit",
            "100",
            "--json",
            "databaseId,status,conclusion,name",
            "--jq",
            ".[] | [.databaseId,.status,.conclusion,.name] | @tsv",
        ],
        "cannot list CI runs",
    )?;
    if runs.is_empty() {
        println!("CI pending: no runs for {commit}");
        return Ok(2);
    }
    let mut summary = Summary::default();
    for row in runs.split('\n') {
        summary.row(row, watch)?
    }
    if let Some(id) = summary.failure {
        println!("CI failed");
        failure_log(id);
        Ok(1)
    } else if summary.pending {
        println!("CI pending");
        Ok(2)
    } else {
        println!("CI passed");
        Ok(0)
    }
}

fn failure_log(id: &str) {
    let log = Command::new("gh")
        .args(["run", "view", id, "--log-failed"])
        .stdin(Stdio::inherit())
        .stderr(Stdio::inherit())
        .output();
    if let Ok(log) = log {
        let tail = ta_core::text::last_lines(&log.stdout, 14);
        let _ = std::io::Write::write_all(&mut std::io::stdout(), tail);
    }
}
