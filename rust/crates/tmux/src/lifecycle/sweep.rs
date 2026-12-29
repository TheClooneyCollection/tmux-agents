//! `agent_sweep_closed` from `bin/lib.sh`: hooks after removal cannot read
//! the removed panes, so close their records from one snapshot, keeping
//! checkpointed work without guessing the lost interval.

use std::{collections::HashSet, fs, io, os::unix::ffi::OsStrExt, path::Path};
use ta_core::{
    ids::valid_agent_id,
    state::{truthy, valid_pane},
};
use ta_store::sessions;

/// `^a[0-9a-f]{12}$`, where `$` also matches before a final newline.
fn agent_file(name: &[u8]) -> Option<&str> {
    let name = std::str::from_utf8(name).ok()?;
    valid_agent_id(name.strip_suffix('\n').unwrap_or(name)).then_some(name)
}

/// Unclosed records bound to a well-formed pane ID.
fn sweep_candidates(dir: &Path) -> io::Result<Vec<(String, Vec<u8>)>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name();
        let Some(id) = agent_file(name.as_bytes()) else {
            continue;
        };
        let r = sessions::read(dir, id.as_bytes()).unwrap_or_default();
        let pane = r.get(&b"pane"[..]).cloned().unwrap_or_default();
        let closed = r.get(&b"closed"[..]).is_some_and(|v| truthy(v));
        if !closed && valid_pane(&pane) {
            found.push((id.to_owned(), pane));
        }
    }
    found.sort();
    Ok(found)
}

/// `agent_sweep_closed`: close records whose panes `live` no longer lists.
/// `live` is `agents_core sweep REGISTRY`; `None` (a failed query) is not
/// evidence of disappearance. Candidates are read before the snapshot and
/// rechecked under each record lock, so a concurrent resume stays open.
pub fn sweep_closed(
    dir: &Path,
    live: impl FnOnce() -> Option<HashSet<Vec<u8>>>,
    now: impl FnOnce() -> u64,
) -> io::Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    let candidates = sweep_candidates(dir)?;
    if candidates.is_empty() {
        return Ok(());
    }
    let Some(live) = live() else { return Ok(()) };
    let now = now().to_string().into_bytes();
    for (id, pane) in candidates.into_iter().filter(|(_, p)| !live.contains(p)) {
        let _lock = sessions::record_lock(dir, id.as_bytes())?;
        let mut r = sessions::read(dir, id.as_bytes()).unwrap_or_default();
        let closed = r.get(&b"closed"[..]).is_some_and(|v| truthy(v));
        if closed || r.get(&b"pane"[..]) != Some(&pane) {
            continue;
        }
        r.insert(b"closed".to_vec(), now.clone());
        r.remove(&b"turn_start"[..]);
        sessions::write(dir, id.as_bytes(), &r).map_err(|e| match e {
            sessions::WriteError::Open(e) | sessions::WriteError::Close(e) => e,
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch() -> PathBuf {
        let name = format!("ta-sweep-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn live(panes: &[&str]) -> Option<HashSet<Vec<u8>>> {
        Some(panes.iter().map(|p| p.as_bytes().to_vec()).collect())
    }

    // dismiss.sh and sub-exit.sh rely on the after-kill hook: records of
    // removed panes close once, keeping work and dropping turn_start.
    #[test]
    fn dismiss_sweep_closes_removed_panes_only() -> io::Result<()> {
        let dir = scratch();
        let gone = "pane=%3\nturn_start=5\nworked=37\n";
        fs::write(dir.join("a000000000001"), gone)?;
        fs::write(dir.join("a000000000002"), "pane=%4\n")?;
        fs::write(dir.join("a000000000003"), "pane=%5\nclosed=9\n")?;
        fs::write(dir.join("a000000000004"), "pane=bad\n")?;
        fs::write(dir.join("notes"), "pane=%6\n")?;
        sweep_closed(&dir, || live(&["%4"]), || 77)?;
        let read = |id: &str| fs::read_to_string(dir.join(id)).unwrap();
        assert_eq!(read("a000000000001"), "closed=77\npane=%3\nworked=37\n");
        assert_eq!(read("a000000000002"), "pane=%4\n");
        assert_eq!(read("a000000000003"), "pane=%5\nclosed=9\n");
        assert_eq!(read("a000000000004"), "pane=bad\n");
        // A failed pane query is not evidence of disappearance.
        fs::write(dir.join("a000000000002"), "pane=%8\n")?;
        sweep_closed(&dir, || None, || 1)?;
        assert_eq!(read("a000000000002"), "pane=%8\n");
        assert!(sweep_closed(&dir.join("absent"), || None, || 1).is_ok());
        Ok(())
    }
}
