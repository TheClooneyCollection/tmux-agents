//! Read the picker snapshot, keeping record bytes intact through the awk pipe.
use crate::{cmd::core::registry::Live, units::Outcome};
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Write},
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::Path,
    process::{Command, ExitCode, Stdio},
};
use ta_core::{
    kv,
    list::graph::{line, Graph, Output, Record},
};
use ta_store::registry::{projected_rows, Error, Probe};
use ta_tmux::cmd::Tmux;

fn read(path: &Path) -> io::Result<(bool, Record)> {
    let data = fs::read(path)?;
    // Path.read_text uses universal newlines even with surrogateescape.
    let mut raw = Vec::with_capacity(data.len());
    let mut bytes = data.iter().copied().peekable();
    while let Some(b) = bytes.next() {
        if b == b'\r' {
            bytes.next_if_eq(&b'\n');
            raw.push(b'\n');
        } else {
            raw.push(b);
        }
    }
    let fields = kv::fields(&raw)
        .into_iter()
        .map(|(k, v)| (k.to_vec(), v.to_vec()))
        .collect();
    Ok((!data.is_empty(), Record(fields)))
}

fn session(path: &Path, id: &[u8], cutoff: i128) -> io::Result<Option<Record>> {
    let (present, mut r) = read(path)?;
    if r.get("closed").is_empty() {
        let meta = path.metadata()?;
        let at = meta.mtime() + i64::from(meta.mtime() < 0 && meta.mtime_nsec() != 0);
        r.0.insert(b"closed".to_vec(), at.to_string().into_bytes());
    }
    let at = r.get("closed");
    if at.len() <= 18
        && at.iter().all(u8::is_ascii_digit)
        && at.iter().fold(0i128, |n, b| n * 10 + i128::from(b - b'0')) < cutoff
    {
        match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let lock = [&b".record-"[..], id, b".lock"].concat();
        let _ = fs::remove_file(path.with_file_name(OsStr::from_bytes(&lock)));
        return Ok(None);
    }
    Ok(present.then_some(r))
}

fn sessions(root: &Path, graph: &Graph, cutoff: i128) -> Vec<(Vec<u8>, Record)> {
    let mut records = vec![];
    let mut locks = vec![];
    for entry in fs::read_dir(root.join("sessions"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = entry.file_name();
        let id = name.as_bytes();
        if id.starts_with(b".work-%")
            && id.ends_with(b".lock")
            && !graph.contains(&id[6..id.len() - 5])
        {
            locks.push(entry.path());
        }
        if !id.starts_with(b".") && entry.path().is_file() {
            if let Ok(Some(r)) = session(&entry.path(), id, cutoff) {
                records.push((id.to_vec(), r));
            }
        }
    }
    for path in locks {
        if path.is_file() {
            let _ = fs::remove_file(path);
        }
    }
    records
}

fn commands(root: &Path) -> Vec<Record> {
    fs::read_dir(root.join("commands"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let id = name.as_bytes();
            if id.starts_with(b".") || !id.ends_with(b".record") || !entry.path().is_file() {
                return None;
            }
            let (present, r) = read(&entry.path()).ok()?;
            present.then_some(r)
        })
        .collect()
}

fn project(path: &[u8]) -> Vec<u8> {
    let git = Command::new("git")
        .arg("-C")
        .arg(OsStr::from_bytes(path))
        .args(["rev-parse", "--show-toplevel"])
        .stderr(Stdio::null())
        .output();
    let mut root = path;
    if let Ok(ref result) = git {
        if result.status.success() {
            root = &result.stdout;
            while let Some(short) = root.strip_suffix(b"\n") {
                root = short;
            }
        }
    }
    if root == env::var_os("HOME").unwrap_or_default().as_bytes() {
        return b"home".to_vec();
    }
    let name = root
        .strip_suffix(b"/")
        .unwrap_or(root)
        .rsplit(|&b| b == b'/')
        .next()
        .unwrap_or_default();
    if name.is_empty() {
        return vec![b'-'];
    }
    name.iter()
        .map(|&b| {
            if b.is_ascii_alphanumeric() || b == b'_' {
                b
            } else {
                b'-'
            }
        })
        .collect()
}

fn snapshot(root: &Path, projection: &str) -> Result<Vec<Vec<String>>, Error> {
    let mut live = Live(Tmux::from_env().ok());
    projected_rows(
        &root.join("registry"),
        "list",
        projection,
        &mut live,
        &Probe::system(),
        env::var_os("TMUX").is_some_and(|v| !v.is_empty()),
    )
}

pub fn run(args: &[OsString]) -> Outcome {
    let [dir, projection, prefix, target, scope, now, days] = args else {
        return None;
    };
    let root = Path::new(dir).parent()?;
    let now = now.to_str()?.trim().parse::<i128>().ok()?;
    let days = days.to_str()?.trim().parse::<i128>().ok()?;
    let cutoff = now.saturating_sub(days.saturating_mul(86400));
    // SAFETY: umask has no preconditions. The Python entry point sets the same mask.
    unsafe { libc::umask(0o077) };
    let rows = match snapshot(root, projection.to_str()?) {
        Ok(rows) => rows,
        Err(Error::Decline) => return None,
        Err(Error::Tmux(msg)) => {
            eprintln!("{}", msg.trim_end_matches('\n'));
            return Some(ExitCode::FAILURE);
        }
        Err(Error::Io(e)) => {
            eprintln!("tmux-agents: {e}");
            return Some(ExitCode::FAILURE);
        }
    };
    let prefix = [prefix.as_bytes(), b"-"].concat();
    let mut out = Output::default();
    let graph = Graph::project(&rows, &prefix, &mut out)?;
    let records = sessions(root, &graph, cutoff);
    let commands = commands(root);
    let current = env::var_os("TMUX_PANE").unwrap_or_default();
    graph.build(
        &records,
        &commands,
        current.as_bytes(),
        target.as_bytes(),
        scope == "all",
        &mut out,
    );
    for path in out.paths {
        line(&mut out.rows, &[b"D", path, &project(path)]);
    }
    Some(if io::stdout().write_all(&out.rows).is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
