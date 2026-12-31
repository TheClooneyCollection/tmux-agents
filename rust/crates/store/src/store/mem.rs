//! The store in memory, for tests: no files, no locks to wait on.
use super::{check, Guard, Store};
use std::{collections::BTreeMap, io, sync::Mutex};

#[derive(Default)]
pub struct MemStore {
    records: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl MemStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every key and its bytes, for assertions.
    pub fn dump(&self) -> BTreeMap<String, Vec<u8>> {
        self.records().clone()
    }

    fn records(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Vec<u8>>> {
        self.records
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Store for MemStore {
    fn get(&self, key: &str) -> io::Result<Option<Vec<u8>>> {
        check(key)?;
        Ok(self.records().get(key).cloned())
    }

    fn put(&self, key: &str, bytes: &[u8]) -> io::Result<()> {
        check(key)?;
        self.records().insert(key.to_owned(), bytes.to_vec());
        Ok(())
    }

    fn add(&self, key: &str, bytes: &[u8]) -> io::Result<()> {
        check(key)?;
        let mut records = self.records();
        let log = records.entry(key.to_owned()).or_default();
        log.extend_from_slice(bytes);
        log.push(b'\n');
        Ok(())
    }

    fn keys(&self, dir: &str) -> io::Result<Vec<String>> {
        let prefix = if dir.is_empty() {
            String::new()
        } else {
            check(dir)?;
            format!("{dir}/")
        };
        let mut names: Vec<String> = self
            .records()
            .keys()
            .filter_map(|k| k.strip_prefix(&prefix))
            .map(|rest| rest.split('/').next().unwrap_or(rest).to_owned())
            .filter(|name| !name.starts_with('.'))
            .collect();
        names.dedup();
        Ok(names)
    }

    fn delete(&self, key: &str) -> io::Result<()> {
        check(key)?;
        self.records().remove(key);
        Ok(())
    }

    fn lock(&self, key: &str) -> io::Result<Guard> {
        check(key)?;
        Ok(Guard { _held: None })
    }
}
