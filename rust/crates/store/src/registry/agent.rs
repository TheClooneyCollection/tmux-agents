//! The typed registry record, and record files read and written through
//! the store layer.
//!
//! [`Agent`] names the fields every writer sets; anything else rides in
//! `extra`, so a record from a newer or older writer survives a round trip.
//! Files keep today's bytes: compact JSON with sorted keys.
use super::{value::checked, Error, Map, Result};
use crate::store::{DirStore, Store};
use serde::{Deserialize, Deserializer, Serialize};
use std::path::Path;
use ta_core::json::Value;

/// One agent's registry record. The registry is the truth; the `_mirror`
/// only remembers the pane option values last copied into it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    pub agent_id: String,
    /// `tmux:%N`, `unix:SOCKET` or `mailbox:ID`.
    #[serde(default)]
    pub address: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alive: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Peer agent IDs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peers: Option<Vec<String>>,
    /// A string, or null once the process is gone. Absent stays absent.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pid: Option<Option<String>>,
    #[serde(rename = "_mirror", default, skip_serializing_if = "Option::is_none")]
    pub mirror: Option<Map>,
    #[serde(flatten)]
    pub extra: Map,
}

/// A present key, null included, is `Some`.
fn present<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

impl Agent {
    /// None when a known field has a type no writer produces.
    pub fn from_map(record: &Map) -> Option<Agent> {
        serde_json::from_value(Value::Object(record.clone())).ok()
    }

    pub fn to_map(&self) -> Map {
        match serde_json::to_value(self) {
            Ok(Value::Object(map)) => map,
            _ => Map::new(),
        }
    }

    pub fn is_direct(&self) -> bool {
        self.address.starts_with("unix:") || self.address == format!("mailbox:{}", self.agent_id)
    }
}

/// The record file name for an agent ID.
pub fn key(id: &str) -> String {
    format!("{id}.json")
}

/// `read_record` through a store: the record whose `agent_id` matches `id`,
/// or empty. Bytes Python reads differently decline.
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
    fn typed_record_round_trips_the_bytes() {
        let store = MemStore::new();
        store.put("a000000000001.json", RECORD.as_bytes()).unwrap();
        let map = read(&store, "a000000000001").unwrap();
        let agent = Agent::from_map(&map).unwrap();
        assert_eq!(agent.name.as_deref(), Some("main"));
        assert_eq!(agent.pid, Some(Some("42".into())));
        assert_eq!(agent.extra.get("role"), Some(&Value::from("main")));
        assert!(!agent.is_direct());
        write(&store, "a000000000001", &agent.to_map()).unwrap();
        assert_eq!(
            store.get("a000000000001.json").unwrap().unwrap(),
            RECORD.as_bytes()
        );
    }

    #[test]
    fn null_pid_absent_fields_and_odd_types() {
        let mut map = Map::new();
        map.insert("agent_id".into(), Value::from("a000000000003"));
        map.insert("address".into(), Value::from("mailbox:a000000000003"));
        map.insert("pid".into(), Value::Null);
        let agent = Agent::from_map(&map).unwrap();
        assert_eq!(agent.pid, Some(None));
        assert!(agent.is_direct());
        assert_eq!(agent.to_map(), map);
        map.insert("alive".into(), Value::from("yes"));
        assert_eq!(Agent::from_map(&map), None);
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
        assert!(matches!(read(&store, "a000000000001"), Err(Error::Decline)));
    }
}
