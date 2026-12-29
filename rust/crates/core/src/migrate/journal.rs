//! The migration journal codec: Perl `encode_json` and `decode_json` of the
//! plan, one JSON character per byte.

use super::{Bytes, Pane, Plan, Record};
use crate::json::{self, Value};
use std::collections::BTreeMap;

fn latin(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

/// Perl prints chars below 256 as bytes and wider ones as UTF-8.
fn unlatin(text: &str) -> Bytes {
    let mut out = Bytes::new();
    for c in text.chars() {
        match u8::try_from(u32::from(c)) {
            Ok(b) => out.push(b),
            Err(_) => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out
}

fn triple(keys: [&str; 3], values: [&Bytes; 3]) -> Value {
    let pairs = keys.iter().zip(values);
    Value::Object(
        pairs
            .map(|(k, v)| (k.to_string(), Value::String(latin(v))))
            .collect(),
    )
}

/// `encode_json($plan)`, with keys sorted.
pub fn encode_plan(plan: &Plan) -> Bytes {
    let names = plan.names.iter();
    let names = names.map(|(k, v)| (latin(k), Value::String(latin(v))));
    let panes = plan.panes.iter();
    let panes = panes.map(|(k, p)| {
        (
            latin(k),
            triple(["name", "id", "closed"], [&p.name, &p.id, &p.closed]),
        )
    });
    let records = plan.records.iter();
    let records = records.map(|r| triple(["old", "id", "text"], [&r.old, &r.id, &r.text]));
    let top = Value::Object(vec![
        ("names".into(), Value::Object(names.collect())),
        ("records".into(), Value::Array(records.collect())),
        ("panes".into(), Value::Object(panes.collect())),
    ]);
    json::dumps(&top, json::Style::Compact).into_bytes()
}

fn members(value: Option<&Value>) -> Option<BTreeMap<Bytes, &Value>> {
    match value {
        None | Some(Value::Null) => Some(BTreeMap::new()),
        Some(Value::Object(pairs)) => Some(pairs.iter().map(|(k, v)| (unlatin(k), v)).collect()),
        Some(_) => None,
    }
}

fn bytes(value: Option<&Value>) -> Option<Bytes> {
    match value {
        None | Some(Value::Null) => Some(Bytes::new()),
        Some(Value::String(s)) => Some(unlatin(s)),
        Some(_) => None,
    }
}

fn field(value: &Value, key: &str) -> Option<Bytes> {
    bytes(members(Some(value))?.get(key.as_bytes()).copied())
}

fn decode_parts(top: &BTreeMap<Bytes, &Value>, plan: &mut Plan) -> Option<()> {
    for (name, id) in members(top.get(b"names".as_slice()).copied())? {
        plan.names.insert(name, bytes(Some(id))?);
    }
    for (pane, v) in members(top.get(b"panes".as_slice()).copied())? {
        let (name, id, closed) = (field(v, "name")?, field(v, "id")?, field(v, "closed")?);
        plan.panes.insert(pane, Pane { name, id, closed });
    }
    let records = match top.get(b"records".as_slice()) {
        None | Some(Value::Null) => &[][..],
        Some(Value::Array(items)) => items,
        Some(_) => return None,
    };
    for r in records {
        let (old, id, text) = (field(r, "old")?, field(r, "id")?, field(r, "text")?);
        plan.records.push(Record { old, id, text });
    }
    Some(())
}

/// `decode_json` of a journal. Missing parts are empty, as Perl
/// autovivifies them; anything malformed is `None`.
pub fn decode_plan(raw: &[u8]) -> Option<Plan> {
    let top = json::parse(std::str::from_utf8(raw).ok()?)?;
    let mut plan = Plan::default();
    decode_parts(&members(Some(&top))?, &mut plan)?;
    Some(plan)
}
