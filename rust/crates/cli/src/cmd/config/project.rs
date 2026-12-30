//! `tmux-agents-config project`: the projects file, locked while it changes.
use super::{io_error, path, publish, Output};
use std::{
    env,
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use ta_core::config::{
    projects::{self, Bytes, Error, Paths, Project},
    sequence,
};

struct Live<'a>(&'a Path);

impl sequence::Backend for Live<'_> {
    fn tmux(&mut self, args: &[&[u8]]) -> Result<Bytes, u8> {
        let out = Command::new("tmux")
            .args(args.iter().map(|a| OsStr::from_bytes(a)))
            .stderr(Stdio::inherit())
            .output()
            .map_err(|e| e.raw_os_error().unwrap_or(255) as u8)?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(out.status.code().unwrap_or(255) as u8)
        }
    }
    fn record(&self, agent: &str) -> Option<Bytes> {
        fs::read(self.0.join(agent)).ok()
    }
}

fn realpath(b: &[u8]) -> Bytes {
    let p = path(b);
    // canonicalize requires the leaf to exist, unlike realpath(strict=False).
    let resolved = p.canonicalize().or_else(|_| {
        let absolute = std::path::absolute(p)?;
        let parent = absolute.parent().unwrap_or(&absolute).canonicalize()?;
        Ok::<PathBuf, io::Error>(parent.join(absolute.file_name().unwrap_or_default()))
    });
    resolved.map_or_else(|_| b.to_vec(), |p| p.as_os_str().as_bytes().to_vec())
}

/// The projects file as read: its lines and parsed rows.
struct Source<'a> {
    name: &'a [u8],
    exists: bool,
    original: Bytes,
    lines: Vec<Bytes>,
    rows: Vec<Project>,
}

pub(super) fn project(args: &[Bytes]) -> Output {
    let [mode, source, target, args @ ..] = args else {
        return Err(Error {
            code: 255,
            stderr: b"project config: missing arguments\n".to_vec(),
        });
    };
    let dest = path(target);
    let mode = mode.as_slice();
    let mut src = source;
    let _lock = if matches!(mode, b"list" | b"records" | b"diff") {
        None
    } else {
        let lock = lock(target, dest)?;
        if dest.is_file() {
            src = target
        }
        Some(lock)
    };
    let home = env::var_os("HOME").unwrap_or_default();
    let paths = Paths {
        home: home.as_bytes(),
        is_dir: &|b| path(b).is_dir(),
        realpath: &realpath,
    };
    let mut source = load(src, &paths)?;
    let done = match mode {
        b"list" => Some((0, projects::list(&source.lines, args, source.exists)?)),
        b"records" => Some((0, projects::records(&source.rows))),
        b"diff" | b"live" => live(mode, args, &mut source, dest, &paths)?,
        _ => edit(mode, args, &mut source, &paths)?,
    };
    if let Some(done) = done {
        return Ok(done);
    }
    let p = path(source.name);
    let permissions = if source.exists {
        Some(p.metadata().map_err(|e| io_error(p, e))?.mode() & 0o777)
    } else {
        None
    };
    publish(dest, &source.lines.concat(), permissions)?;
    Ok((0, Bytes::new()))
}

/// Create the target's directory and hold `TARGET.lock` exclusively.
fn lock(target: &[u8], dest: &Path) -> Result<File, Error> {
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir).map_err(|e| io_error(dir, e))?
    }
    let name = [target, b".lock"].concat();
    let p = path(&name);
    let lock = OpenOptions::new()
        .create(true)
        .append(true)
        .open(p)
        .map_err(|e| io_error(p, e))?;
    lock.lock().map_err(|e| io_error(p, e))?;
    Ok(lock)
}

fn load<'a>(src: &'a [u8], paths: &Paths<'_>) -> Result<Source<'a>, Error> {
    let p = path(src);
    let exists = p.is_file();
    let original = if exists {
        fs::read(p).map_err(|e| io_error(p, e))?
    } else {
        Bytes::new()
    };
    let lines = projects::split_lines(&original);
    let mut stderr = Bytes::new();
    let rows = projects::parse_projects(&lines, src, paths, &mut stderr);
    let _ = io::stderr().write_all(&stderr);
    let rows = rows.map_err(|code| Error {
        code,
        stderr: Bytes::new(),
    })?;
    Ok(Source {
        name: src,
        exists,
        original,
        lines,
        rows,
    })
}

/// `diff` and `live`: compare with, or snapshot, the live tmux session.
/// `None` means the snapshot changed the lines and they are written.
fn live(
    mode: &[u8],
    args: &[Bytes],
    source: &mut Source,
    dest: &Path,
    paths: &Paths<'_>,
) -> Result<Option<(u8, Bytes)>, Error> {
    let [session, dir, ..] = args else {
        return Err(Error {
            code: 255,
            stderr: b"live snapshot requires session and records directory\n".to_vec(),
        });
    };
    let mut backend = Live(path(dir));
    if mode == b"diff" {
        let (rows, src) = (&source.rows, source.name);
        return sequence::diff(&mut backend, paths, rows, src, session, args.len() > 2).map(Some);
    }
    source.lines = sequence::snapshot(&mut backend, paths, &source.lines, &source.rows, session)?;
    if dest.is_file() && source.lines.concat() == source.original {
        return Ok(Some((0, Bytes::new())));
    }
    Ok(None)
}

/// The editing modes. `None` means the lines changed and are written.
fn edit(
    mode: &[u8],
    args: &[Bytes],
    source: &mut Source,
    paths: &Paths<'_>,
) -> Result<Option<(u8, Bytes)>, Error> {
    let exists = source.exists;
    let output =
        projects::edit(mode, &mut source.lines, &source.rows, args, paths).map_err(|mut e| {
            if !exists && e.code == 255 {
                e.code = 2
            }
            e
        })?;
    let Some(data) = output else {
        return Ok(Some((0, Bytes::new())));
    };
    let _ = io::stdout().write_all(&data);
    Ok(None)
}
