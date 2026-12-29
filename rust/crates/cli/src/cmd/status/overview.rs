use super::{Error, Options, Result, Row, HOST};
use std::{
    collections::BTreeMap,
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use ta_core::{
    ids::valid_agent_id,
    json::{self, Value},
};
use ta_store::{
    notes,
    paths::{mission_root, Paths},
};
// Keep the shared profile reader's snapshot on stdin, including large live records.
fn pipe(cmd: &mut Command, data: &str) -> Result<String> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| Error::Fail)?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(data.as_bytes())
        .map_err(|_| Error::Fail)?;
    let out = child.wait_with_output().map_err(|_| Error::Fail)?;
    if !out.status.success() {
        return Err(Error::Fail);
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
pub(super) fn profile_records(snapshot: &str) -> Result<String> {
    pipe(
        &mut HOST.command(
            r#". "${0%/*}/tmux-agents-chain-profile.sh"
chain_profile_panes="$(cat)"
chain_profile_read_records
printf %s "$chain_profile_records""#,
        ),
        snapshot,
    )
}
pub(super) fn profile(snapshot: &str, records: &str, me: &Row, p: &Row, peer: bool) -> Result<()> {
    let mut cmd = HOST.command(r#". "${0%/*}/tmux-agents-chain-profile.sh"
IFS= read -r -d '' chain_profile_panes
chain_profile_records="$(cat)"
chain_profile_snapshot_ready=1
warn_launch_hooks "$1" "$2" "$3" "$4"
warn_missing_role "$1" "$4" "$3" >&2
chain_profile_lookup "$5"
if [ -n "$chain_profile_blob" ]; then
 printf 'chain: root=%s active=%s revision=%s\nfuture roles:\n' "$chain_profile_root" "$chain_profile_name" "$chain_profile_revision"
 chain_roles_print '' 1 1
 [ "$6" = actual ] || _chain_profile_scope members "$5"
fi
if [ "$6" = actual ]; then _chain_profile_scope actual "$5"
elif [ -z "$chain_profile_blob" ]; then
 echo roles:
 chain_roles_resolve
 chain_roles_print '' 1 1
fi"#);
    cmd.args([
        me[10],
        me[17],
        me[1],
        me[2],
        p[0],
        if peer { "actual" } else { "members" },
    ]);
    print!(
        "{}",
        pipe(
            &mut cmd,
            &format!("{}\0{records}", snapshot.trim_end_matches('\n'))
        )?
    );
    Ok(())
}
fn files(dir: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| !p.file_name().unwrap().as_encoded_bytes().starts_with(b"."))
}
pub(super) fn tail(data: &[u8], n: usize) {
    let start = data
        .iter()
        .enumerate()
        .rev()
        .skip(1)
        .filter(|(_, b)| **b == b'\n')
        .nth(n - 1)
        .map_or(0, |(i, _)| i + 1);
    let _ = std::io::stdout().write_all(&data[start..]);
}
pub(super) fn overview(me: &Row, o: &Options) -> Result<()> {
    let paths = Paths::from_env();
    let cwd = env::current_dir().map_err(|_| Error::Fail)?;
    let root = mission_root(&cwd).map_err(|_| Error::Fail)?;
    let mut args = vec!["list", "--from", me[1]];
    if o.full {
        args.push("--all")
    }
    let missions = HOST.call(r#""${0%/*}/tmux-agents-mission" "$@""#, &args)?;
    if !missions.is_empty() {
        println!("missions:\n{missions}");
        logs(
            &paths.mission_directory(&cwd).map_err(|_| Error::Fail)?,
            me[1],
            o.full,
        );
    }
    if valid_agent_id(me[13]) {
        if o.notes {
            let mut read =
                HOST.command(r#". "${0%/*}/notes-lib.sh"; _notes_store read "$1" 0 0 0 ''"#);
            if !read.arg(me[13]).status().is_ok_and(|s| s.success()) {
                return Err(Error::Fail);
            }
        } else {
            unread(&notes::notes_dir(&paths).join(me[13]))
        }
    }
    let pending = files(&paths.mailbox_root())
        .flat_map(|p| files(&p.join("new")))
        .filter(|p| {
            matches!(
                p.extension().and_then(|s| s.to_str()),
                Some("msg" | "sending" | "undelivered")
            )
        })
        .chain(
            files(&paths.message_queue_dir()).filter(|p| p.extension().is_some_and(|e| e == "msg")),
        )
        .filter(|p| p.is_file())
        .count();
    if pending > 0 {
        println!("messages: {pending} queued or undelivered (this server)")
    }
    handoff(&root, o.handoff)
}
fn logs(dir: &Path, name: &str, full: bool) {
    let mut records: Vec<_> = files(dir)
        .filter(|p| {
            p.file_name().unwrap().as_encoded_bytes().starts_with(b"M")
                && p.extension().is_some_and(|e| e == "mission")
        })
        .collect();
    records.sort();
    for path in records {
        let Ok(record) = fs::read_to_string(&path) else {
            continue;
        };
        let field = |k: &str| record.lines().rev().find_map(|line| line.strip_prefix(k));
        if field("owner=") != Some(name) || (!full && field("status=") == Some("done")) {
            continue;
        }
        let log = path.with_extension("log");
        if let Ok(data) = fs::read(&log) {
            println!("{} recent log:", log.file_name().unwrap().to_string_lossy());
            tail(&data, 3);
        }
    }
}
fn unread(dir: &Path) {
    let cursor = fs::read_to_string(dir.join(".cursor"))
        .unwrap_or_default()
        .lines()
        .next()
        .unwrap_or("")
        .trim_end()
        .parse::<u64>()
        .unwrap_or(0) as f64;
    let mut senders = BTreeMap::new();
    let mut count = 0;
    for file in files(dir).filter(|p| p.extension().is_some_and(|e| e == "json")) {
        let Some(Value::Object(fields)) =
            fs::read_to_string(file).ok().and_then(|s| json::parse(&s))
        else {
            continue;
        };
        let field = |k: &str| {
            fields
                .iter()
                .rev()
                .find(|(key, _)| key == k)
                .and_then(|(_, v)| match v {
                    Value::String(s) | Value::Number(s) => Some(s.as_str()),
                    _ => None,
                })
        };
        let number = |k| {
            field(k)
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or_default()
        };
        if number("id") > cursor && number("at") > notes::now().floor() - 604800. {
            *senders
                .entry(field("from_name").unwrap_or("unknown").to_owned())
                .or_insert(0) += 1;
            count += 1;
        }
    }
    if count > 0 {
        let names = senders
            .iter()
            .map(|(s, n)| format!("{s} ({n})"))
            .collect::<Vec<_>>();
        println!("notes: {count} unread; {}", names.join(", "));
    }
}
fn handoff(root: &Path, show: bool) -> Result<()> {
    let file = root.join("HANDOFF.md");
    if !file.is_file() {
        println!("HANDOFF.md: none");
        return Ok(());
    }
    let git = |args: &[&str]| Command::new("git").current_dir(root).args(args).output();
    let state = if git(&["ls-files", "--", "HANDOFF.md"]).is_ok_and(|o| !o.stdout.is_empty()) {
        "WARNING: tracked"
    } else if git(&["check-ignore", "-q", "HANDOFF.md"]).is_ok_and(|o| o.status.success()) {
        "present, untracked, ignored"
    } else {
        "present, untracked, not ignored"
    };
    let data = fs::read(file).map_err(|_| Error::Fail)?;
    println!(
        "HANDOFF.md: {state} ({} lines)",
        data.iter().filter(|b| **b == b'\n').count()
    );
    if show {
        let _ = std::io::stdout().write_all(&data);
    }
    Ok(())
}
