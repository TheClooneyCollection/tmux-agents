//! The board history record and its cache file.
use std::{fs, path::Path};
use ta_core::json::{self, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub subject: String,
    pub time: u64,
}

/// A document the branch changed. Its source is always `branch`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doc {
    pub path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    pub commits: Vec<Commit>,
    pub docs: Vec<Doc>,
}

impl History {
    pub fn to_json(&self) -> Value {
        let s = |v: &str| Value::String(v.to_owned());
        let commits = self.commits.iter().map(|c| {
            Value::Object(vec![
                ("sha".into(), s(&c.sha)),
                ("subject".into(), s(&c.subject)),
                ("time".into(), Value::Number(c.time.to_string())),
            ])
        });
        let docs = self.docs.iter().map(|d| {
            Value::Object(vec![
                ("path".into(), s(&d.path)),
                ("source".into(), s("branch")),
            ])
        });
        Value::Object(vec![
            ("commits".into(), Value::Array(commits.collect())),
            ("docs".into(), Value::Array(docs.collect())),
        ])
    }

    /// A cache record this module did not write counts as a miss.
    fn from_json(value: &Value) -> Option<Self> {
        let mut out = History::default();
        for c in list(field(value, "commits"))? {
            let time = match field(c, "time")? {
                Value::Number(n) => n.parse().ok()?,
                _ => return None,
            };
            let (sha, subject) = (text(field(c, "sha"))?, text(field(c, "subject"))?);
            out.commits.push(Commit { sha, subject, time });
        }
        for d in list(field(value, "docs"))? {
            let path = text(field(d, "path"))?;
            out.docs.push(Doc { path });
        }
        Some(out)
    }
}

/// Python dicts keep the last duplicate key.
pub(super) fn field<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    match value {
        Value::Object(f) => f.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v),
        _ => None,
    }
}

pub(super) fn text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(s) => Some(s.clone()),
        _ => None,
    }
}

pub(super) fn list(value: Option<&Value>) -> Option<&Vec<Value>> {
    match value? {
        Value::Array(items) => Some(items),
        _ => None,
    }
}

pub(super) fn cached(path: &Path, key: &str) -> Option<History> {
    let text = String::from_utf8(fs::read(path).ok()?).ok()?;
    let record = json::parse(&text)?;
    match field(&record, "key")? {
        Value::String(k) if k == key => History::from_json(field(&record, "data")?),
        _ => None,
    }
}
