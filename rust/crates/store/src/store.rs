//! One read/write layer for state: a JSON file per record and a JSON Lines
//! file per append-only log, under keys that are relative paths.
//!
//! [`Store`] holds the byte-level primitives. Locking and the atomic replace
//! live inside each implementation; the typed helpers below add serde on top.
//! [`DirStore`] is the real one, [`MemStore`] the in-memory one for tests.
use serde::{de::DeserializeOwned, Serialize};
use std::io;

mod dir;
#[cfg(any(test, feature = "testkit"))]
mod mem;
pub use dir::DirStore;
#[cfg(any(test, feature = "testkit"))]
pub use mem::MemStore;

/// Held while a lock key is locked; dropping it releases the lock.
pub struct Guard {
    _held: Option<std::fs::File>,
}

pub trait Store {
    /// The bytes stored at `key`, or None when there is no record.
    fn get(&self, key: &str) -> io::Result<Option<Vec<u8>>>;
    /// Replace `key` with `bytes` atomically: readers see old or new, never part.
    fn put(&self, key: &str, bytes: &[u8]) -> io::Result<()>;
    /// Append one line (`bytes` plus a newline) to the log at `key`.
    fn add(&self, key: &str, bytes: &[u8]) -> io::Result<()>;
    /// Names directly under `dir` (`""` for the root), sorted, without dot files.
    fn keys(&self, dir: &str) -> io::Result<Vec<String>>;
    /// Remove `key`; a missing record is not an error.
    fn delete(&self, key: &str) -> io::Result<()>;
    /// Hold the exclusive lock named `key` until the guard drops.
    fn lock(&self, key: &str) -> io::Result<Guard>;
}

/// A shared store, so a test can keep a handle on what it handed out.
impl<T: Store + ?Sized> Store for std::sync::Arc<T> {
    fn get(&self, key: &str) -> io::Result<Option<Vec<u8>>> {
        (**self).get(key)
    }
    fn put(&self, key: &str, bytes: &[u8]) -> io::Result<()> {
        (**self).put(key, bytes)
    }
    fn add(&self, key: &str, bytes: &[u8]) -> io::Result<()> {
        (**self).add(key, bytes)
    }
    fn keys(&self, dir: &str) -> io::Result<Vec<String>> {
        (**self).keys(dir)
    }
    fn delete(&self, key: &str) -> io::Result<()> {
        (**self).delete(key)
    }
    fn lock(&self, key: &str) -> io::Result<Guard> {
        (**self).lock(key)
    }
}

/// Keys are relative paths of plain names: no root, `.` or `..` parts.
pub fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains('\0'))
}

pub(crate) fn check(key: &str) -> io::Result<()> {
    if valid_key(key) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid store key {key:?}"),
        ))
    }
}

fn encode<T: Serialize>(value: &T) -> io::Result<Vec<u8>> {
    serde_json::to_vec(value).map_err(io::Error::other)
}

/// The record at `key`. A missing or undecodable record is None, so a file
/// this version cannot read never stops the command that reads it.
pub fn read<T: DeserializeOwned>(store: &dyn Store, key: &str) -> io::Result<Option<T>> {
    Ok(store
        .get(key)?
        .and_then(|bytes| serde_json::from_slice(&bytes).ok()))
}

pub fn write<T: Serialize>(store: &dyn Store, key: &str, value: &T) -> io::Result<()> {
    store.put(key, &encode(value)?)
}

/// Read, change and write `key` under the lock `lock`. A missing or
/// undecodable record starts from `T::default()`.
pub fn update<T, R>(
    store: &dyn Store,
    lock: &str,
    key: &str,
    change: impl FnOnce(&mut T) -> R,
) -> io::Result<R>
where
    T: Serialize + DeserializeOwned + Default,
{
    let _guard = store.lock(lock)?;
    let mut value = read(store, key)?.unwrap_or_default();
    let out = change(&mut value);
    write(store, key, &value)?;
    Ok(out)
}

/// Append one JSON Lines entry to the log at `key`.
pub fn append<T: Serialize>(store: &dyn Store, key: &str, entry: &T) -> io::Result<()> {
    store.add(key, &encode(entry)?)
}

/// The entries of the log at `key`, oldest first. Lines that do not decode
/// (a torn last line, an entry from a newer version) are skipped.
pub fn lines<T: DeserializeOwned>(store: &dyn Store, key: &str) -> io::Result<Vec<T>> {
    let bytes = store.get(key)?.unwrap_or_default();
    Ok(bytes
        .split(|&b| b == b'\n')
        .filter(|line| !line.is_empty())
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect())
}

#[cfg(test)]
mod tests;
