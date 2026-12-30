use super::{Error, Options, Result, Row};
use crate::cmd::chain_profile::{lookup, parse_records, read_records, records_text, Scope};
use std::{
    collections::BTreeMap,
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};
use ta_core::{
    config::active::Active,
    ids::valid_agent_id,
    json::{self, Value},
    launch::{warn_launch_hooks, warn_missing_role},
    roles,
    settings::Settings,
};
use ta_store::{
    notes,
    paths::{mission_root, Paths},
};
use ta_tmux::{cmd::Tmux, options};
/// `chain_profile_read_records` over the status snapshot.
pub(super) fn profile_records(snapshot: &str) -> Result<String> {
    let records = read_records(snapshot.as_bytes()).map_err(|()| Error::Fail)?;
    Ok(String::from_utf8_lossy(&records_text(&records)).into_owned())
}
/// Launch warnings, then the live chain profile and its members, or the
/// resolved roles when no profile is active. Stdout waits for success.
pub(super) fn profile(snapshot: &str, records: &str, me: &Row, p: &Row, peer: bool) -> Result<()> {
    let mut out = warn_launch_hooks(me[10], me[17], me[1].as_bytes(), me[2]);
    let _ = std::io::stderr().write_all(&warn_missing_role(me[10], me[2], me[1].as_bytes()));
    let records = parse_records(records.as_bytes());
    let scope = Scope::new(snapshot.as_bytes(), &records);
    let owner = p[0].as_bytes();
    let (root, active) = lookup(&scope, owner).map_err(|()| Error::Fail)?;
    if let (Some(root), Some(active)) = (&root, &active) {
        for part in [
            b"chain: root=",
            &root.id[..],
            b" active=",
            &active.name,
            b" revision=",
        ] {
            out.extend_from_slice(part);
        }
        out.extend_from_slice(&active.revision);
        out.extend_from_slice(b"\nfuture roles:\n");
        out.extend(profile_table(active, "", true, true));
        if !peer {
            out.extend(scope.members(false, owner));
        }
    }
    if peer {
        out.extend(scope.members(true, owner));
    } else if active.is_none() {
        out.extend_from_slice(b"roles:\n");
        out.extend(resolved_roles()?);
    }
    let _ = std::io::stdout().write_all(&out);
    Ok(())
}
/// `chain_roles_resolve; chain_roles_print '' 1 1` with no overrides.
fn resolved_roles() -> Result<Vec<u8>> {
    let tmux = Some(Tmux::from_env_or_plain());
    let mut settings = Settings::new(|| {
        tmux.as_ref()
            .map_or_else(Vec::new, |t| options::show_options(Some(t)))
    });
    let homes = options::codex_homes(tmux.as_ref(), &mut settings);
    let known = |a: &std::ffi::OsStr| crate::cmd::chain_profile::known(a, &homes);
    let rows = roles::resolve(
        &[],
        &roles::Overrides::new(),
        |k: &str| env::var_os(k),
        &mut settings,
        known,
    )
    .map_err(Error::Die)?;
    roles::print(&rows, "", true, true).map_err(Error::Die)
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
fn mission_list(name: &str, full: bool) -> Result<String> {
    let mut args = vec!["run", "list", "--from", name];
    if full {
        args.push("--all")
    }
    let output = super::unit("mission")
        .args(args)
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|_| Error::Fail)?;
    if !output.status.success() {
        return Err(Error::Fail);
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .trim_end_matches('\n')
        .into())
}
pub(super) fn overview(me: &Row, o: &Options) -> Result<()> {
    let paths = Paths::from_env();
    let cwd = env::current_dir().map_err(|_| Error::Fail)?;
    let root = mission_root(&cwd).map_err(|_| Error::Fail)?;
    let missions = mission_list(me[1], o.full)?;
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
            if let Err(e) = crate::cmd::notes::read(me[13], "0", false, false) {
                let _ = crate::cmd::notes::failed(e);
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

pub(crate) fn profile_table(active: &Active, selected: &str, sources: bool, args: bool) -> Vec<u8> {
    let mut out = Vec::new();
    for (role, row) in roles::ROLES.into_iter().zip(&active.rows) {
        if !selected.is_empty() && selected != role {
            continue;
        }
        if selected.is_empty() || sources || args {
            out.extend(role.as_bytes());
            out.push(b'\t');
        }
        out.extend(&row.agent);
        if args {
            out.push(b'\t');
            let value: &[u8] = if row.args.is_empty() { b"-" } else { &row.args };
            out.extend(value);
        }
        if sources {
            out.push(b'\t');
            out.extend(&row.source);
        }
        out.push(b'\n');
    }
    out
}
