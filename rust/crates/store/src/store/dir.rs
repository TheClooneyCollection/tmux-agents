//! The store on disk: one file per key under a root directory.
use super::{check, Guard, Store};
use crate::{atomic, lock};
use std::{
    fs::{self, DirBuilder, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

/// Records are private: files 0600, directories 0700.
pub struct DirStore {
    root: PathBuf,
}

impl DirStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        DirStore { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn path(&self, key: &str) -> io::Result<PathBuf> {
        check(key)?;
        Ok(self.root.join(key))
    }

    fn parent(&self, path: &Path) -> io::Result<()> {
        match path.parent() {
            Some(dir) => DirBuilder::new().recursive(true).mode(0o700).create(dir),
            None => Ok(()),
        }
    }
}

fn missing<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

impl Store for DirStore {
    fn get(&self, key: &str) -> io::Result<Option<Vec<u8>>> {
        missing(fs::read(self.path(key)?))
    }

    fn put(&self, key: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.path(key)?;
        self.parent(&path)?;
        atomic::replace(&path, bytes, None, None).map_err(|e| match e {
            atomic::ReplaceError::TemporaryRecordError(e) | atomic::ReplaceError::Io(e) => e,
        })
    }

    fn add(&self, key: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.path(key)?;
        self.parent(&path)?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)?;
        // One write per entry: O_APPEND keeps concurrent entries whole.
        let mut line = Vec::with_capacity(bytes.len() + 1);
        line.extend_from_slice(bytes);
        line.push(b'\n');
        file.write_all(&line)
    }

    fn keys(&self, dir: &str) -> io::Result<Vec<String>> {
        let path = if dir.is_empty() {
            self.root.clone()
        } else {
            self.path(dir)?
        };
        let Some(entries) = missing(fs::read_dir(path))? else {
            return Ok(Vec::new());
        };
        let mut names = Vec::new();
        for entry in entries {
            if let Ok(name) = entry?.file_name().into_string() {
                if !name.starts_with('.') {
                    names.push(name);
                }
            }
        }
        names.sort();
        Ok(names)
    }

    fn delete(&self, key: &str) -> io::Result<()> {
        missing(fs::remove_file(self.path(key)?)).map(drop)
    }

    fn lock(&self, key: &str) -> io::Result<Guard> {
        let path = self.path(key)?;
        self.parent(&path)?;
        // Created private before flock opens it.
        let mut options = OpenOptions::new();
        options.append(true).create(true).mode(0o600).open(&path)?;
        Ok(Guard {
            _held: Some(lock::locked(&path, true)?),
        })
    }
}
