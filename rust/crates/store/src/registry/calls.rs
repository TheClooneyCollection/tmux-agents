//! The registry actions commands call: `set`, `unset`, `sync`, `get`,
//! `names`, `sweep` and `ask`, each under the private umask.

use super::{
    clean, get as field, key_of, registry_rows, scalar, snapshot, string, valid_changes, Error,
    Panes, Probe, Records, Result, Row, Snap,
};
use std::path::Path;

/// `f` under umask 0o077, the caller's mask put back afterwards.
pub fn private_umask<T>(f: impl FnOnce() -> T) -> T {
    // SAFETY: umask has no preconditions; the old mask is put back below.
    let mask = unsafe { libc::umask(0o077) };
    let result = f();
    // SAFETY: as above.
    unsafe { libc::umask(mask) };
    result
}

/// A non-empty `TMUX`: direct registries then still snapshot tmux.
fn tmux_set() -> bool {
    std::env::var_os("TMUX").is_some_and(|v| !v.is_empty())
}

fn rows(root: &Path, action: &str, panes: &mut dyn Panes) -> Result<(Vec<Row>, Records)> {
    let probe = Probe::system();
    private_umask(|| registry_rows(root, action, "", panes, &probe, tmux_set()))
}

/// Set (or with `unset`, remove) pane options and record them. Changes
/// `set_options` refuses decline.
pub fn set(
    root: &Path,
    panes: &mut dyn Panes,
    pane: &str,
    changes: &[String],
    unset: bool,
) -> Result<()> {
    if !valid_changes(pane, changes, unset) {
        return Err(Error::Decline);
    }
    let snap = Snap {
        target: pane,
        changes,
        unset,
        ..Snap::default()
    };
    private_umask(|| snapshot(root, panes, &snap)).map(drop)
}

/// Reconcile every pane record with tmux and prune the gone ones.
pub fn sync(root: &Path, panes: &mut dyn Panes) -> Result<()> {
    rows(root, "sync", panes).map(drop)
}

/// The pane's values for `keys`, `None` when the pane has no record.
pub fn values(
    root: &Path,
    panes: &mut dyn Panes,
    pane: &str,
    keys: &[&str],
) -> Result<Option<Vec<String>>> {
    let links = keys
        .iter()
        .any(|k| ["@parent", "@peers", "parent", "peers"].contains(k));
    let snap = Snap {
        read: pane,
        links,
        ..Snap::default()
    };
    let (rows, _) = private_umask(|| snapshot(root, panes, &snap))?;
    let Some(row) = rows.iter().find(|r| r.pane == pane) else {
        return Ok(None);
    };
    let values = keys.iter().map(|k| field(&row.live, key_of(k)));
    values
        .map(|v| v.map_or(Ok(String::new()), scalar))
        .collect::<Result<_>>()
        .map(Some)
}

/// Each record's name, kind and cwd.
pub fn names(root: &Path, panes: &mut dyn Panes) -> Result<Vec<[String; 3]>> {
    let (_, records) = rows(root, "names", panes)?;
    let mut out = Vec::new();
    for (_, r) in &records {
        let name = scalar(field(r, "name").ok_or(Error::Decline)?)?;
        let kind = scalar(field(r, "kind").ok_or(Error::Decline)?)?;
        out.push([name, kind, clean(string(r, "cwd")?)]);
    }
    Ok(out)
}

/// The panes a snapshot found, in order.
pub fn sweep(root: &Path, panes: &mut dyn Panes) -> Result<Vec<String>> {
    let (rows, _) = rows(root, "sweep", panes)?;
    Ok(rows.into_iter().map(|r| r.pane).collect())
}

/// The ask snapshot: `PANE|AGENT_ID|NAME|MISSION|LAST_REQUESTER|PEERS`
/// lines, newline separated.
pub fn ask(root: &Path, panes: &mut dyn Panes) -> Result<String> {
    let (rows, _) = rows(root, "ask", panes)?;
    let mut lines = Vec::new();
    for row in &rows {
        let mut fields = vec![row.pane.as_str()];
        for key in ["agent_id", "name", "mission", "last_requester", "peers"] {
            fields.push(string(&row.live, key)?);
        }
        lines.push(fields.join("|"));
    }
    Ok(lines.join("\n"))
}
