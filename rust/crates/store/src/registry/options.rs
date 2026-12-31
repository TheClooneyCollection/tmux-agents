//! Option writers keep the record current. Once tmux has taken a pane
//! option, the record's field and its `_mirror` entry take the same value,
//! so the record is the truth without waiting for the next snapshot, and
//! that snapshot sees no divergence. `parent` and `peers` hold IDs in the
//! record, which only a snapshot can map, so they wait for it. Nothing here
//! runs tmux or a process: the pane's record is found by ID or address.
use super::{agent, Map, Result, OPTIONS};
use crate::store::Store;
use ta_core::{ids::valid_agent_id, json::Value};

/// The registry keys and values among `pairs` of (pane option, value); an
/// unset option is an empty value, as a snapshot reads it.
fn plain<'a>(pairs: &[(&str, &'a str)]) -> Vec<(&'static str, &'a str)> {
    pairs
        .iter()
        .filter_map(|&(option, value)| {
            let key = OPTIONS.iter().find(|(_, o)| *o == option)?.0;
            (!matches!(key, "parent" | "peers")).then_some((key, value))
        })
        .collect()
}

/// The one record at `address`: by `aid` when given, else by scanning.
/// Several records at one address are ambiguous and left to a snapshot.
fn find(store: &dyn Store, aid: Option<&str>, address: &str) -> Result<Option<(String, Map)>> {
    let at = |record: &Map| record.get("address").and_then(Value::as_str) == Some(address);
    if let Some(id) = aid {
        let record = agent::read(store, id)?;
        return Ok(at(&record).then(|| (id.to_owned(), record)));
    }
    let mut found = None;
    for name in store.keys("")? {
        let Some(id) = name.strip_suffix(".json").filter(|id| valid_agent_id(id)) else {
            continue;
        };
        let record = agent::read(store, id)?;
        if at(&record) {
            if found.is_some() {
                return Ok(None);
            }
            found = Some((id.to_owned(), record));
        }
    }
    Ok(found)
}

/// Write `pairs` of (pane option, value) to the record of `pane` in the
/// registry `store`, under its `.lock`. False when nothing was written: no
/// registry field among the pairs, or no single record for the pane.
pub fn record_options(
    store: &dyn Store,
    pane: &str,
    aid: Option<&str>,
    pairs: &[(&str, &str)],
) -> Result<bool> {
    let fields = plain(pairs);
    if fields.is_empty() {
        return Ok(false);
    }
    let _guard = store.lock(".lock")?;
    let Some((id, mut record)) = find(store, aid, &format!("tmux:{pane}"))? else {
        return Ok(false);
    };
    let mut mirror = match record.get("_mirror") {
        Some(Value::Object(mirror)) => mirror.clone(),
        None => Map::new(),
        // A snapshot declines such a record; leave it to Python's rules.
        Some(_) => return Ok(false),
    };
    for (key, value) in fields {
        record.insert(key.into(), Value::String(value.into()));
        mirror.insert(key.into(), Value::String(value.into()));
    }
    record.insert("_mirror".into(), Value::Object(mirror));
    agent::write(store, &id, &record)?;
    Ok(true)
}

/// [`record_options`] on the registry directory `root`; a missing
/// directory has no records.
pub fn record_options_at(
    root: &std::path::Path,
    pane: &str,
    aid: Option<&str>,
    pairs: &[(&str, &str)],
) -> Result<bool> {
    if !root.is_dir() {
        return Ok(false);
    }
    record_options(&crate::store::DirStore::new(root), pane, aid, pairs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MemStore;

    const A: &str = "a000000000001";
    const B: &str = "a000000000002";

    fn seed(store: &MemStore, id: &str, pane: &str) {
        let raw = format!(
            r#"{{"_mirror":{{"state":"idle"}},"address":"tmux:{pane}","agent_id":"{id}","state":"idle"}}"#
        );
        store.put(&agent::key(id), raw.as_bytes()).unwrap();
    }

    #[test]
    fn option_writes_reach_the_record_and_its_mirror() {
        let store = MemStore::new();
        seed(&store, A, "%1");
        seed(&store, B, "%2");
        let pairs = [
            ("@state", "working"),
            ("@parent", "x"),
            ("@notes_idle_since", "9"),
        ];
        assert!(record_options(&store, "%2", None, &pairs).unwrap());
        let record = agent::read(&store, B).unwrap();
        assert_eq!(record["state"], "working");
        assert_eq!(record["_mirror"]["state"], "working");
        assert!(
            record.get("parent").is_none(),
            "parent waits for a snapshot"
        );
        assert_eq!(agent::read(&store, A).unwrap()["state"], "idle");
        assert!(record_options(&store, "%1", Some(A), &[("@tracked", "1")]).unwrap());
        assert_eq!(agent::read(&store, A).unwrap()["_mirror"]["tracked"], "1");
    }

    #[test]
    fn option_writes_skip_what_a_snapshot_must_settle() {
        let store = MemStore::new();
        assert!(!record_options(&store, "%1", None, &[("@state", "x")]).unwrap());
        seed(&store, A, "%1");
        assert!(!record_options(&store, "%1", None, &[("@peers", "x")]).unwrap());
        assert!(!record_options(&store, "%1", Some(B), &[("@state", "x")]).unwrap());
        seed(&store, B, "%1");
        assert!(!record_options(&store, "%1", None, &[("@state", "x")]).unwrap());
        assert_eq!(agent::read(&store, A).unwrap()["state"], "idle");
        let odd = format!(r#"{{"_mirror":1,"address":"tmux:%3","agent_id":"{A}"}}"#);
        store.put(&agent::key(A), odd.as_bytes()).unwrap();
        assert!(!record_options(&store, "%3", Some(A), &[("@state", "x")]).unwrap());
    }
}
