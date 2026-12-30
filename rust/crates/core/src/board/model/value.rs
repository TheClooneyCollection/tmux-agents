//! Record and JSON value helpers shared by the board model.
use super::Record;
use crate::json::Value;
use std::fmt::Display;

pub(super) fn s(v: &str) -> Value {
    Value::String(v.to_owned())
}

pub(super) fn num(v: impl Display) -> Value {
    Value::Number(v.to_string())
}

pub(super) fn obj(fields: &[(&str, Value)]) -> Value {
    Value::Object(
        fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
    )
}

pub(super) fn field<'a>(r: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    r.iter().find(|e| e.0 == key).map(|e| &e.1)
}

pub fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(fields) => field(fields, key),
        _ => None,
    }
}

/// Python `dict[key] = value`: an existing key keeps its position.
pub(super) fn set(r: &mut Record, key: &str, value: Value) {
    match r.iter_mut().find(|e| e.0 == key) {
        Some(entry) => entry.1 = value,
        None => r.push((key.to_owned(), value)),
    }
}

pub(super) fn text(v: Option<&Value>) -> &str {
    match v {
        Some(Value::String(t)) => t,
        _ => "",
    }
}

pub(super) fn items(v: Option<&Value>) -> &[Value] {
    match v {
        Some(Value::Array(a)) => a,
        _ => &[],
    }
}

pub(super) fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::Number(n)) => !matches!(n.parse::<f64>(), Ok(f) if f == 0.0),
        Some(Value::String(t)) => !t.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
        Some(Value::Bool(true)) => true,
    }
}

pub(super) fn digits(t: &str) -> bool {
    !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())
}

pub(super) fn hex12(t: &str, first: &[u8]) -> bool {
    t.len() == 13
        && first.contains(&t.as_bytes()[0])
        && t[1..]
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A non-negative Python int of any width; orders numerically.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Int(pub(super) usize, pub(super) String);

pub(super) fn int(t: &str) -> Int {
    let t = t.trim_start_matches('0');
    let t = if t.is_empty() { "0" } else { t };
    Int(t.len(), t.to_owned())
}

pub(super) fn int_value(v: Option<&Value>) -> Int {
    match v {
        Some(Value::String(t) | Value::Number(t)) => int(t),
        _ => int("0"),
    }
}

/// Python `clean` over decode form: escaped bytes stay, NUL becomes a space.
pub fn clean(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\0' {
            match chars.next() {
                Some('\0') | None => out.push(' '),
                Some(byte) => {
                    out.push('\0');
                    out.push(byte);
                }
            }
        } else if c.is_ascii_control() {
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out
}

/// JSON strings hold real NULs; decode form doubles them.
pub(super) fn escape(t: &str) -> String {
    t.replace('\0', "\0\0")
}
