//! `ensure_agent_ids` with `_migrate_agent_ids_locked` (its embedded Perl)
//! and `migrate_turn_state`. Only writers call these, never display paths,
//! tool hooks or module loading.

use super::{ctx, file, identity_lock, query, raw, set, text, Tmux};
use crate::{atomic, lock, paths};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io;
use std::os::unix::{ffi::OsStrExt, fs::DirBuilderExt};
use std::path::{Path, PathBuf};
use ta_core::ids;
use ta_core::migrate::{self, Bytes, Names, Plan};

type Panes = BTreeMap<Bytes, migrate::Pane>;

/// `ensure_agent_ids [ROOT]`: migrate legacy records once. Call before a
/// queue shared lock; a completed migration touches nothing but the marker.
/// `ROOT` defaults to `/tmp/tmux-agents-UID/queue`.
pub fn ensure_agent_ids(t: &mut impl Tmux, dir: &Path, root: Option<&Path>) -> io::Result<()> {
    if dir.join(".ids-v1").is_file() {
        return Ok(());
    }
    let _guard = identity_lock(lock::Mode::Exclusive)?;
    migrate_agent_ids_locked(t, dir, root)
}

/// `_migrate_agent_ids_locked`: the caller holds the identity lock. The
/// journal records the original names and options before anything changes
/// and is replayed until the final marker is written.
pub fn migrate_agent_ids_locked(
    t: &mut impl Tmux,
    dir: &Path,
    root: Option<&Path>,
) -> io::Result<()> {
    if dir.join(".ids-v1").is_file() {
        return Ok(());
    }
    let default = paths::identity_lock().parent().unwrap().to_owned();
    let sock = dir.parent().and_then(Path::file_name).unwrap_or_default();
    let queue = root.unwrap_or(&default).join(sock);
    fs::create_dir_all(dir)?;
    let (ok, out) = raw(
        t,
        "list-panes -a -F",
        &[migrate::ID_FORMAT.as_bytes()],
        false,
    );
    ok.then_some(())
        .ok_or_else(|| io::Error::other("tmux snapshot failed"))?;
    let live = migrate::parse_panes(&out);
    let files = record_files(dir)?;
    backup(dir, &files)?;
    let mut used = migrate::used_ids(&live, &files);
    let plan = journal_plan(dir, &live, &files, &mut used)?;
    apply_records(dir, &plan)?;
    apply_panes(t, &plan, &live, &used)?;
    // Flat legacy metadata has no reliable server owner. Never inspect it.
    // Only metadata queued or undelivered on this server may be migrated.
    apply_meta(&queue, &plan.names)?;
    replace(&dir.join(".ids-v1"), b"1\n")?;
    ctx(fs::remove_file(dir.join(".ids-journal")), "unlink journal")
}

fn journal_plan(
    dir: &Path,
    live: &Panes,
    files: &[(Bytes, Bytes)],
    used: &mut BTreeSet<Bytes>,
) -> io::Result<Plan> {
    let journal = dir.join(".ids-journal");
    if journal.is_file() {
        let plan = migrate::decode_plan(&read(&journal)?);
        return plan
            .ok_or_else(|| io::Error::other(format!("malformed journal: {}", journal.display())));
    }
    let plan = migrate::plan(live, files, used, &mut ids::random_hex12)?;
    replace(&journal, &migrate::encode_plan(&plan))?;
    Ok(plan)
}

fn replace(path: &Path, data: &[u8]) -> io::Result<()> {
    atomic::replace(path, data, None, None).map_err(io::Error::other)
}

fn read(path: &Path) -> io::Result<Bytes> {
    ctx(fs::read(path), path.display())
}

/// Sorted regular files (symlinks followed) that `keep` accepts.
fn listing(dir: &Path, keep: impl Fn(&[u8]) -> bool) -> io::Result<Vec<Bytes>> {
    let mut names = Vec::new();
    for entry in ctx(fs::read_dir(dir), dir.display())? {
        let name = entry?.file_name().as_bytes().to_vec();
        if keep(&name) && file(dir, &name).is_file() {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

fn record_files(dir: &Path) -> io::Result<Vec<(Bytes, Bytes)>> {
    let names = listing(dir, |n| !n.starts_with(b"."))?;
    names
        .into_iter()
        .map(|n| Ok((n.clone(), read(&file(dir, &n))?)))
        .collect()
}

/// Publish a complete, permanent snapshot before any migration writes. A
/// killed copy leaves only a staging directory; a retry copies the still
/// untouched records afresh. A published backup is never replaced.
fn backup(dir: &Path, files: &[(Bytes, Bytes)]) -> io::Result<()> {
    let published = dir.join(".pre-ids-v1");
    if published.is_dir() {
        return Ok(());
    }
    if dir.join(".ids-journal").exists() {
        let message = "migration journal exists without original backup";
        return Err(io::Error::other(format!("{message}: {}", dir.display())));
    }
    let stage = stage_dir(dir)?;
    for (name, _) in files {
        let mut to = File::create(file(&stage, name))?;
        ctx(
            io::copy(&mut File::open(file(dir, name))?, &mut to),
            format!("backup {}", text(name)),
        )?;
    }
    ctx(
        fs::rename(&stage, &published),
        format!("publish backup {}", published.display()),
    )
}

/// `tempdir(".pre-ids-v1.XXXXXX")`: a fresh mode 0700 directory.
fn stage_dir(dir: &Path) -> io::Result<PathBuf> {
    loop {
        let stage = dir.join(format!(".pre-ids-v1.{}", &ids::random_hex12()?[..6]));
        match fs::DirBuilder::new().mode(0o700).create(&stage) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            result => return result.map(|()| stage),
        }
    }
}

fn apply_records(dir: &Path, plan: &Plan) -> io::Result<()> {
    for record in &plan.records {
        replace(
            &file(dir, &record.id),
            &migrate::record_text(record, &plan.names),
        )?;
        // Delete only after the replacement is complete, including same-name
        // ID-shaped legacy records (fresh IDs never reuse a source filename).
        let old = file(dir, &record.old);
        if old.is_file() && record.old != record.id {
            ctx(
                fs::remove_file(&old),
                format!("unlink {}", text(&record.old)),
            )?;
        }
    }
    Ok(())
}

fn apply_panes(
    t: &mut impl Tmux,
    plan: &Plan,
    live: &Panes,
    used: &BTreeSet<Bytes>,
) -> io::Result<()> {
    for (pane, v) in plan.panes.iter().filter(|(p, _)| live.contains_key(*p)) {
        let closed = migrate::closed_ids(&v.closed, &plan.names, used);
        let id_ok = v.name.is_empty() || set(t, pane, b"@agent_id", &v.id);
        for (ok, key) in [
            (id_ok, "@agent_id"),
            (id_ok && set(t, pane, b"@closed", &closed), "@closed"),
        ] {
            ok.then_some(())
                .ok_or_else(|| io::Error::other(format!("tmux set {} {key} failed", text(pane))))?;
        }
    }
    Ok(())
}

fn apply_meta(queue: &Path, names: &Names) -> io::Result<()> {
    let metas = if queue.is_dir() {
        listing(queue, |n| n.ends_with(b".meta"))?
    } else {
        Vec::new()
    };
    for path in metas.iter().map(|name| file(queue, name)) {
        if let Some(text) = migrate::meta_text(&read(&path)?, names) {
            replace(&path, &text)?;
        }
    }
    Ok(())
}

fn migrated(t: &mut impl Tmux) -> bool {
    query(
        t,
        "show-options -sqv @tmux_agents_state_version",
        &[],
        false,
    )
    .1 == b"1"
}

/// `migrate_turn_state`: settle retired ledger waits and attention once per
/// server. Only writers call it, never display paths or tool hooks. A lock
/// file serializes first writers; the server option is authoritative.
/// `set_state` is `agent_set_state PANE STATE`.
pub fn migrate_turn_state(
    t: &mut impl Tmux,
    sessions: &Path,
    set_state: &mut dyn FnMut(&[u8], &str),
) -> io::Result<()> {
    if migrated(t) {
        return Ok(());
    }
    let dir = sessions.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let _guard = lock::locked(&dir.join(".state-migration.lock"), true)?;
    if migrated(t) {
        return Ok(());
    }
    let out = raw(
        t,
        "list-panes -a -F",
        &[migrate::TURN_FORMAT.as_bytes()],
        false,
    )
    .1;
    for row in migrate::turn_rows(&out) {
        settle(t, &row, set_state);
        for key in migrate::RETIRED_KEYS.map(|k| format!("@{k}")) {
            raw(t, "set-option -pu -t", &[&row.pane, key.as_bytes()], false);
        }
    }
    // Only this server's fixed ledger child; never the queue or retained messages.
    let ledger = dir.join("requests");
    let _ = match fs::symlink_metadata(&ledger) {
        Ok(info) if info.is_dir() => fs::remove_dir_all(&ledger),
        Ok(_) => fs::remove_file(&ledger),
        Err(_) => Ok(()),
    };
    let (ok, _) = raw(t, "set-option -s @tmux_agents_state_version 1", &[], false);
    ok.then_some(())
        .ok_or_else(|| io::Error::other("tmux set-option failed"))
}

fn settle(t: &mut impl Tmux, row: &migrate::TurnRow, set_state: &mut dyn FnMut(&[u8], &str)) {
    match migrate::turn(row) {
        migrate::Turn::Keep => {}
        migrate::Turn::Settle(state) => set_state(&row.pane, state),
        migrate::Turn::IfWaiting(state) => {
            if migrate::waiting(
                &query(t, "show-options -pqv -t", &[&row.pane, b"@activity"], false).1,
            ) {
                set_state(&row.pane, state);
                raw(t, "set-option -pu -t", &[&row.pane, b"@activity"], false);
            }
        }
    }
}
