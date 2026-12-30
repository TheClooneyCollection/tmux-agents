//! Python value semantics on records, and `read_record`.

use super::{Error, Map, Result};
use std::{fs, io, path::Path};
use ta_core::json::{self, Style, Value};

pub fn get<'a>(map: &'a Map, key: &str) -> Option<&'a Value> {
    map.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// `d[key] = value`: replace in place or append.
pub fn put(map: &mut Map, key: &str, value: Value) {
    match map.iter_mut().find(|(k, _)| k == key) {
        Some(entry) => entry.1 = value,
        None => map.push((key.to_owned(), value)),
    }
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

/// A string-valued key Python would use as `str`; anything else declines.
pub fn string<'a>(map: &'a Map, key: &str) -> Result<&'a str> {
    as_str(get(map, key)).ok_or(Error::Decline)
}

/// Python truthiness.
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n != "0",
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
    }
}

/// Python `==` on JSON values: dicts ignore order, `True == 1`.
pub fn py_eq(a: &Value, b: &Value) -> bool {
    let number = |v: &Value| match v {
        Value::Bool(b) => Some(if *b { "1" } else { "0" }.to_owned()),
        Value::Number(n) => Some(n.clone()),
        _ => None,
    };
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => map_eq(x, y),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| py_eq(a, b))
        }
        (Value::Bool(_) | Value::Number(_), Value::Bool(_) | Value::Number(_)) => {
            number(a) == number(b)
        }
        _ => a == b,
    }
}

pub fn map_eq(a: &Map, b: &Map) -> bool {
    a.len() == b.len()
        && a.iter()
            .all(|(k, v)| get(b, k).is_some_and(|other| py_eq(v, other)))
}

/// `str(value)` for scalars. Containers would print a Python repr.
pub fn py_str(value: &Value) -> Result<String> {
    Ok(match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.clone(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        _ => return Err(Error::Decline),
    })
}

/// Numbers Python would write back unchanged: plain integers only.
pub(super) fn canonical(value: &Value) -> bool {
    match value {
        Value::Number(n) => {
            let digits = n.strip_prefix('-').unwrap_or(n);
            n != "-0"
                && !digits.is_empty()
                && digits.bytes().all(|b| b.is_ascii_digit())
                && (digits == "0" || !digits.starts_with('0'))
        }
        Value::Array(items) => items.iter().all(canonical),
        Value::Object(fields) => fields.iter().all(|(_, v)| canonical(v)),
        _ => true,
    }
}

/// `clean`: tabs, newlines and carriage returns become spaces.
pub fn clean(value: &str) -> String {
    value.replace(['\t', '\n', '\r'], " ")
}

/// `str.split()` with no separator.
pub(super) fn py_split(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c))
        .filter(|s| !s.is_empty())
}

pub fn dumps(record: &Map) -> String {
    json::dumps(&Value::Object(record.clone()), Style::Default)
}

/// `read_record`: the record whose `agent_id` matches its file stem, or empty.
pub fn read_record(path: &Path) -> Result<Map> {
    let raw = match fs::read(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(e.into()),
    };
    let raw = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw);
    // json.loads detects UTF-16 and UTF-32 from NUL bytes.
    if raw.iter().take(4).any(|&b| b == 0) {
        return Err(Error::Decline);
    }
    let Ok(text) = std::str::from_utf8(raw) else {
        return Ok(Map::new());
    };
    let Some(value) = json::parse(text) else {
        // Lone surrogates and NaN parse in Python only.
        let lower = text.to_ascii_lowercase();
        if lower.contains("\\ud") || text.contains("NaN") || text.contains("Infinity") {
            return Err(Error::Decline);
        }
        return Ok(Map::new());
    };
    if !canonical(&value) {
        return Err(Error::Decline);
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    match value {
        Value::Object(record) if as_str(get(&record, "agent_id")) == Some(stem) => Ok(record),
        _ => Ok(Map::new()),
    }
}
