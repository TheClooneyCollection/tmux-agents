//! `tmux-agents migrate`: format 1 state to format 2. Every file to convert
//! is first copied into one verified backup; then each is converted under
//! its store's lock; legacy queue messages are listed and copied, never
//! moved or dropped; the state marker is written last.
//! A crash resumes into the same backup, and a second run converts only
//! what is still format 1.
mod backup;
mod scan;

use crate::{atomic, convert, lock, sessions, state_version};
use scan::{Item, Kind};
use std::{
    any::Any,
    fs, io,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

/// The directories `migrate` reads and writes.
pub struct Roots {
    /// `<state>/tmux-agents`.
    pub base: PathBuf,
    /// `<config>/tmux-agents`.
    pub config: PathBuf,
    /// `/tmp/tmux-agents-UID/queue`, one directory per server.
    pub queue: PathBuf,
}

/// A root's `chain_legacy` snapshot as a named profile's TSV rows.
pub struct Legacy {
    pub name: String,
    pub rows: Vec<u8>,
}

/// What a run did, or would do, one line each.
pub type Report = Vec<String>;

/// Migrate, or with `dry` only report the plan. `stamp` names a new backup.
pub fn run(roots: &Roots, legacy: &[Legacy], dry: bool, stamp: &str) -> Result<Report, Report> {
    let fail = |e: io::Error| vec![format!("migrate: {e}")];
    let blocked = scan::unmigrated_ids(&roots.base);
    if !blocked.is_empty() {
        return Err(blocked
            .iter()
            .map(|s| format!("migrate: server {s} has agent records from before IDs; run any tmux-agents command in that tmux server first"))
            .collect());
    }
    let items = scan::items(roots).map_err(fail)?;
    let profiles = new_profiles(roots, legacy);
    let mut report = plan(&items, &profiles, dry);
    let format = state_version::read(&roots.base).map_err(fail)?;
    if items.is_empty() && profiles.is_empty() && format == state_version::Marker::Format(2) {
        return Ok(vec!["state is format 2; nothing to migrate".into()]);
    }
    if dry {
        return Ok(report);
    }
    let root = backup::open(&roots.base, stamp).map_err(fail)?;
    for item in &items {
        backup::save(&root, roots, &item.path).map_err(fail)?;
    }
    report.extend(apply_all(&items).map_err(fail)?);
    report.extend(queue_notes(&items));
    report.extend(write_profiles(roots, &profiles).map_err(fail)?);
    let marker = state_version::path(&roots.base);
    atomic::replace(&marker, &state_version::render(2), None, Some(0o644))
        .map_err(|e| fail(io::Error::other(e)))?;
    report.push(format!("backup: {}", root.display()));
    report.push("state is format 2".into());
    let text: String = report.iter().map(|l| format!("{l}\n")).collect();
    atomic::replace(&root.join("report.txt"), text.as_bytes(), None, Some(0o600))
        .map_err(|e| fail(io::Error::other(e)))?;
    backup::finish(&root).map_err(fail)?;
    Ok(report)
}

/// The legacy snapshots not yet saved as a profile.
fn new_profiles<'a>(roots: &Roots, legacy: &'a [Legacy]) -> Vec<&'a Legacy> {
    let dir = roots.config.join("chain-profiles");
    let saved = |n: &str| {
        ["json", "tsv"]
            .iter()
            .any(|e| dir.join(format!("{n}.{e}")).exists())
    };
    legacy.iter().filter(|l| !saved(&l.name)).collect()
}

/// Counts per store, lossy fields and queue files, before anything runs.
fn plan(items: &[Item], profiles: &[&Legacy], dry: bool) -> Report {
    let verb = if dry { "would convert" } else { "converting" };
    let kinds = [
        Kind::Session,
        Kind::Meta,
        Kind::Command,
        Kind::Mission,
        Kind::Profile,
    ];
    let mut report: Report = kinds
        .iter()
        .map(|&k| (k, items.iter().filter(|i| i.kind == k).count()))
        .filter(|(_, n)| *n > 0)
        .map(|(k, n)| format!("{verb} {n} {}", k.label()))
        .collect();
    for item in items {
        if item.kind == Kind::Queue {
            report.push(format!("legacy queue file: {}", item.path.display()));
            continue;
        }
        let converted = fs::read(&item.path).map(|raw| scan::convert(item.kind, &item.path, &raw));
        match converted {
            Ok(Ok(c)) if !c.lossy.is_empty() => report.push(lossy(&item.path, &c.lossy)),
            Ok(Err(e)) => report.push(format!("cannot convert {}: {e}", item.path.display())),
            _ => (),
        }
    }
    for p in profiles {
        let verb = if dry { "would add" } else { "adding" };
        report.push(format!("{verb} chain profile {} from chain_legacy", p.name));
    }
    report
}

fn lossy(path: &Path, fields: &[String]) -> String {
    format!(
        "lossy UTF-8 in {}: {} (original in the backup)",
        path.display(),
        fields.join(", ")
    )
}

/// The store lock a writer of this file holds.
fn guard(item: &Item) -> io::Result<Box<dyn Any>> {
    let dir = item.path.parent().unwrap_or(Path::new("."));
    let name = item.path.file_name().unwrap_or_default().as_encoded_bytes();
    Ok(match item.kind {
        Kind::Session => Box::new(sessions::record_lock(dir, name)?),
        Kind::Meta => Box::new(lock::locked(
            &dir.parent().unwrap_or(dir).join(".publish.lock"),
            true,
        )?),
        Kind::Command => Box::new(lock::locked(&dir.join(".lock"), true)?),
        Kind::Mission => Box::new(lock::writer(dir)?),
        Kind::Profile | Kind::Queue => Box::new(()),
    })
}

fn apply_all(items: &[Item]) -> io::Result<Report> {
    let mut report = Report::new();
    for item in items.iter().filter(|i| i.kind != Kind::Queue) {
        if let Some(line) = apply(item)? {
            report.push(line);
        }
    }
    Ok(report)
}

/// Convert one file in place under its lock; a profile moves to its JSON,
/// and a TSV left beside a JSON is stale and only removed.
fn apply(item: &Item) -> io::Result<Option<String>> {
    let _held = guard(item)?;
    let raw = match fs::read(&item.path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let target = scan::target(item);
    if item.kind == Kind::Profile && target.exists() {
        fs::remove_file(&item.path)?;
        return Ok(Some(format!("removed stale {}", item.path.display())));
    }
    let converted = match scan::convert(item.kind, &item.path, &raw) {
        Ok(c) => c,
        Err(e) => return Ok(Some(format!("left {}: {e}", item.path.display()))),
    };
    let mode = fs::metadata(&item.path)?.permissions().mode() & 0o7777;
    atomic::replace(&target, &converted.value, None, Some(mode)).map_err(io::Error::other)?;
    if target != item.path {
        fs::remove_file(&item.path)?;
    }
    Ok(None)
}

/// Legacy queue files are only copied into the backup and listed: tmux-ask
/// imports them on its next delivery in their server, as before. The queue
/// is shared by every state under `/tmp`, so `migrate` never moves it.
fn queue_notes(items: &[Item]) -> Report {
    match items.iter().filter(|i| i.kind == Kind::Queue).count() {
        0 => Report::new(),
        n => vec![format!(
            "{n} legacy queue files left in place (copies in the backup); tmux-ask imports them in their server"
        )],
    }
}

fn write_profiles(roots: &Roots, profiles: &[&Legacy]) -> io::Result<Report> {
    let dir = roots.config.join("chain-profiles");
    let mut report = Report::new();
    for p in profiles {
        match convert::profile(&p.rows) {
            Ok(c) => {
                fs::create_dir_all(&dir)?;
                atomic::replace(
                    &dir.join(format!("{}.json", p.name)),
                    &c.value,
                    None,
                    Some(0o644),
                )
                .map_err(io::Error::other)?;
            }
            Err(e) => report.push(format!(
                "cannot add chain profile {}: {}",
                p.name,
                e.trim_end()
            )),
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests;
