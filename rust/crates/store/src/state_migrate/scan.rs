//! What `migrate` converts: every format 1 file of the converted stores,
//! found by walking the state and config directories. A file whose
//! conversion is its own bytes is already format 2 and left out.
use super::Roots;
use crate::convert::{self, Converted};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use ta_core::{ids::valid_agent_id, kv, mission::format};

/// The store a file belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Session,
    Meta,
    Command,
    Mission,
    Profile,
    /// A legacy queue file: copied into the backup and listed, never touched.
    Queue,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Session => "session records",
            Kind::Meta => "mailbox .meta files",
            Kind::Command => "shell command records",
            Kind::Mission => "mission records, logs and tasks",
            Kind::Profile => "chain profiles",
            Kind::Queue => "legacy queue files",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    pub path: PathBuf,
}

/// The format 2 bytes of a file, from either format, so a second run and a
/// half-converted log give the same bytes. Profiles fail like their reader.
pub fn convert(kind: Kind, path: &Path, raw: &[u8]) -> Result<Converted<Vec<u8>>, String> {
    let old = |raw: &[u8]| kv::old_lines(raw.to_vec());
    Ok(match kind {
        Kind::Session | Kind::Command => convert::kv_record_bytes(&old(raw)),
        Kind::Meta => convert::meta_record(&old(raw)),
        Kind::Mission => match path.extension().and_then(|e| e.to_str()) {
            Some("mission") => convert::mission_record(&format::record(raw.to_vec())),
            _ => convert::tsv_rows(&format::rows(raw.to_vec())),
        },
        Kind::Profile => convert::profile(raw)?,
        Kind::Queue => Converted {
            value: raw.to_vec(),
            lossy: Vec::new(),
        },
    })
}

/// Where a profile's format 2 file goes: `NAME.json` beside `NAME.tsv`.
pub fn target(item: &Item) -> PathBuf {
    match item.kind {
        Kind::Profile => item.path.with_extension("json"),
        _ => item.path.clone(),
    }
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    paths.sort();
    paths
}

fn name(path: &Path) -> &str {
    path.file_name().and_then(|n| n.to_str()).unwrap_or("")
}

/// The per-server state directories: those holding a store directory.
pub fn sockets(base: &Path) -> Vec<PathBuf> {
    let stores = ["sessions", "mailbox", "registry", "commands"];
    entries(base)
        .into_iter()
        .filter(|p| !name(p).starts_with('.') && p.is_dir())
        .filter(|p| stores.iter().any(|s| p.join(s).is_dir()))
        .collect()
}

fn socket_files(socket: &Path) -> Vec<Item> {
    let item = |kind, path| Item { kind, path };
    let mut found = Vec::new();
    for p in entries(&socket.join("sessions")) {
        if valid_agent_id(name(&p)) && p.is_file() {
            found.push(item(Kind::Session, p));
        }
    }
    for mailbox in entries(&socket.join("mailbox")) {
        for sub in ["new", "cur"] {
            let metas = entries(&mailbox.join(sub)).into_iter();
            found.extend(
                metas
                    .filter(|p| name(p).ends_with(".meta"))
                    .map(|p| item(Kind::Meta, p)),
            );
        }
    }
    for p in entries(&socket.join("commands")) {
        if name(&p).ends_with(".record") && !name(&p).starts_with('.') {
            found.push(item(Kind::Command, p));
        }
    }
    found
}

fn other_files(roots: &Roots) -> Vec<Item> {
    let mut found = Vec::new();
    for project in entries(&roots.base.join("missions")) {
        for p in entries(&project) {
            if matches!(
                p.extension().and_then(|e| e.to_str()),
                Some("mission" | "log" | "tasks")
            ) {
                found.push(Item {
                    kind: Kind::Mission,
                    path: p,
                });
            }
        }
    }
    for p in entries(&roots.config.join("chain-profiles")) {
        if name(&p).ends_with(".tsv") {
            found.push(Item {
                kind: Kind::Profile,
                path: p,
            });
        }
    }
    found
}

/// A server whose agent IDs were never migrated: its records are older than
/// either format, and `migrate` refuses until a command there has run.
pub fn unmigrated_ids(base: &Path) -> Vec<String> {
    let records = |s: &Path| {
        entries(&s.join("sessions"))
            .iter()
            .any(|p| !name(p).starts_with('.'))
    };
    sockets(base)
        .into_iter()
        .filter(|s| records(s) && !s.join("sessions/.ids-v1").is_file())
        .map(|s| name(&s).to_owned())
        .collect()
}

/// Every file `migrate` must touch, in a stable order.
pub fn items(roots: &Roots) -> io::Result<Vec<Item>> {
    let mut all = Vec::new();
    for socket in sockets(&roots.base) {
        all.extend(socket_files(&socket));
        let queue = roots.queue.join(name(&socket));
        let queued = entries(&queue)
            .into_iter()
            .filter(|p| p.is_file() && !name(p).starts_with('.'));
        all.extend(queued.map(|path| Item {
            kind: Kind::Queue,
            path,
        }));
    }
    all.extend(other_files(roots));
    let mut planned = Vec::new();
    for item in all {
        let raw = match fs::read(&item.path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        let unchanged = convert(item.kind, &item.path, &raw).is_ok_and(|c| c.value == raw);
        if item.kind == Kind::Queue || item.kind == Kind::Profile || !unchanged {
            planned.push(item);
        }
    }
    Ok(planned)
}
