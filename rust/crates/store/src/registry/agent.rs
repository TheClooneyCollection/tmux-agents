//! Registry record files read and written through the store layer. Files
//! keep today's bytes: compact JSON with sorted keys.
use super::{value::checked, Error, Map, Result};
use crate::store::{DirStore, Store};
use std::path::Path;

/// The record file name for an agent ID.
pub fn key(id: &str) -> String {
    format!("{id}.json")
}

/// `read_record` through a store: the record whose `agent_id` matches `id`,
/// or empty.
pub fn read(store: &dyn Store, id: &str) -> Result<Map> {
    match store.get(&key(id))? {
        None => Ok(Map::new()),
        Some(raw) => checked(&raw, id),
    }
}

pub fn write(store: &dyn Store, id: &str, record: &Map) -> Result<()> {
    store.put(&key(id), super::dumps(record).as_bytes())?;
    Ok(())
}

/// `read_record` for a record file path.
pub fn read_path(path: &Path) -> Result<Map> {
    let (store, id) = split(path)?;
    read(&store, id)
}

/// Write a record file path atomically.
pub fn write_path(path: &Path, record: &Map) -> Result<()> {
    let (store, id) = split(path)?;
    write(&store, id, record)
}

fn split(path: &Path) -> Result<(DirStore, &str)> {
    let id = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(".json"))
        .ok_or(Error::Decline)?;
    let dir = path.parent().unwrap_or(Path::new("."));
    Ok((DirStore::new(dir), id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MemStore;

    const RECORD: &str = concat!(
        r#"{"_mirror":{"name":"main","peers":["a000000000002"]},"activity":"x","#,
        r#""address":"tmux:%1","agent_id":"a000000000001","alive":true,"name":"main","#,
        r#""peers":["a000000000002"],"pid":"42","role":"main"}"#
    );

    #[test]
    fn record_round_trips_the_bytes() {
        let store = MemStore::new();
        store.put("a000000000001.json", RECORD.as_bytes()).unwrap();
        let map = read(&store, "a000000000001").unwrap();
        assert_eq!(map.get("role"), Some(&ta_core::json::Value::from("main")));
        write(&store, "a000000000001", &map).unwrap();
        assert_eq!(
            store.get("a000000000001.json").unwrap().unwrap(),
            RECORD.as_bytes()
        );
    }

    #[test]
    fn records_for_another_id_or_unreadable_bytes_are_empty() {
        let store = MemStore::new();
        assert!(read(&store, "a000000000001").unwrap().is_empty());
        store
            .put("a000000000001.json", br#"{"agent_id":"a000000000009"}"#)
            .unwrap();
        assert!(read(&store, "a000000000001").unwrap().is_empty());
        store.put("a000000000001.json", b"not json").unwrap();
        assert!(read(&store, "a000000000001").unwrap().is_empty());
        store
            .put("a000000000001.json", br#"{"agent_id":NaN}"#)
            .unwrap();
        assert!(read(&store, "a000000000001").unwrap().is_empty());
    }
}
