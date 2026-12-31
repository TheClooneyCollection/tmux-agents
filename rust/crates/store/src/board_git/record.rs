//! The board history record and its cache file.
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};
use ta_core::json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commit {
    pub sha: String,
    pub subject: String,
    pub time: u64,
}

/// A document the branch changed. Its source is always `branch`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "DocRecord", from = "DocRecord")]
pub struct Doc {
    pub path: String,
}

#[derive(Serialize, Deserialize)]
struct DocRecord {
    path: String,
    #[serde(default = "branch")]
    source: String,
}
fn branch() -> String {
    "branch".into()
}
impl From<Doc> for DocRecord {
    fn from(d: Doc) -> Self {
        DocRecord {
            path: d.path,
            source: branch(),
        }
    }
}
impl From<DocRecord> for Doc {
    fn from(d: DocRecord) -> Self {
        Doc { path: d.path }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
    pub commits: Vec<Commit>,
    pub docs: Vec<Doc>,
}

impl History {
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}

/// The cache file: the history for one key. Fields stay in key order.
#[derive(Serialize, Deserialize)]
struct Record<'a> {
    data: std::borrow::Cow<'a, History>,
    #[serde(borrow)]
    key: std::borrow::Cow<'a, str>,
}

pub(super) fn encode(key: &str, history: &History) -> String {
    let record = Record {
        data: std::borrow::Cow::Borrowed(history),
        key: key.into(),
    };
    serde_json::to_string(&record).unwrap_or_default()
}

/// A cache record this module did not write counts as a miss.
pub(super) fn cached(path: &Path, key: &str) -> Option<History> {
    let bytes = fs::read(path).ok()?;
    let record: Record = serde_json::from_slice(&bytes).ok()?;
    (record.key == key).then(|| record.data.into_owned())
}
