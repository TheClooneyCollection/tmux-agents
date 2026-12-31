//! Record value accessors, and `read_record`.

use super::{Error, Map, Result};
use std::path::Path;
use ta_core::json::{self, Value};

pub fn get<'a>(map: &'a Map, key: &str) -> Option<&'a Value> {
    map.get(key)
}

pub fn put(map: &mut Map, key: &str, value: Value) {
    map.insert(key.to_owned(), value);
}

pub(super) fn text(value: &str) -> Value {
    Value::String(value.to_owned())
}

pub(super) fn as_str(value: Option<&Value>) -> Option<&str> {
    match value {
        Some(Value::String(s)) => Some(s),
        _ => None,
    }
}

/// A string-valued key; anything else declines.
pub fn string<'a>(map: &'a Map, key: &str) -> Result<&'a str> {
    as_str(get(map, key)).ok_or(Error::Decline)
}

/// A flag: set only when it is JSON `true`.
pub fn flag(value: &Value) -> bool {
    value.as_bool() == Some(true)
}

/// A scalar's text: a string as is, numbers and booleans as JSON, null as
/// empty. Containers decline.
pub fn scalar(value: &Value) -> Result<String> {
    Ok(match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Number(_) | Value::Bool(_) => value.to_string(),
        _ => return Err(Error::Decline),
    })
}

/// `clean`: tabs, newlines and carriage returns become spaces.
pub fn clean(value: &str) -> String {
    value.replace(['\t', '\n', '\r'], " ")
}

pub fn dumps(record: &Map) -> String {
    json::dumps(&Value::Object(record.clone()))
}

/// `read_record`: the record whose `agent_id` matches its file stem, or empty.
pub fn read_record(path: &Path) -> Result<Map> {
    super::agent::read_path(path)
}

/// A record file's bytes for `stem`: unreadable or foreign records are empty.
pub(super) fn checked(raw: &[u8], stem: &str) -> Result<Map> {
    let raw = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw);
    let value = std::str::from_utf8(raw).ok().and_then(json::parse);
    match value {
        Some(Value::Object(record)) if as_str(get(&record, "agent_id")) == Some(stem) => Ok(record),
        _ => Ok(Map::new()),
    }
}
