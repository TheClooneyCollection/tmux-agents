//! Record and JSON value helpers shared by the board model.
use super::Record;
use crate::json::Value;
use std::fmt::Display;

pub(super) fn s(v: &str) -> Value {
    Value::String(v.to_owned())
}

/// A JSON number from its decimal text; text that is no number stays a string.
pub(super) fn num(v: impl Display) -> Value {
    crate::json::number(v)
}

pub(super) fn obj(fields: &[(&str, Value)]) -> Value {
    Value::Object(
        fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
    )
}

pub(super) fn field<'a>(r: &'a Record, key: &str) -> Option<&'a Value> {
    r.get(key)
}

pub fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.get(key)
}

pub(super) fn set(r: &mut Record, key: &str, value: Value) {
    r.insert(key.to_owned(), value);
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

/// A decimal count or time; text that is no number is 0, and one too wide
/// for u64 saturates.
pub(super) fn uint(t: &str) -> u64 {
    match t.parse() {
        Ok(n) => n,
        Err(_) if digits(t) => u64::MAX,
        Err(_) => 0,
    }
}

pub(super) fn uint_value(v: Option<&Value>) -> u64 {
    match v {
        Some(Value::String(t)) => uint(t),
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
        _ => 0,
    }
}

/// Control characters become spaces over decode form: escaped bytes stay,
/// a NUL becomes a space.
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

/// The text of a scalar: a string as is, any other scalar as JSON; none for
/// containers.
pub(super) fn scalar(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(t) => Some(t.clone()),
        Value::Array(_) | Value::Object(_) => None,
        other => Some(other.to_string()),
    }
}

/// The number in a scalar whose text is all ASCII digits.
pub(super) fn digit_uint(v: Option<&Value>) -> Option<u64> {
    scalar(v).filter(|t| digits(t)).map(|t| uint(&t))
}
