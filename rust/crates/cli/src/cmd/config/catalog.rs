//! `tmux-agents-config profile`: the saved chain profile catalog.
use super::{io_error, path, publish, stdin};
use std::{
    env,
    fs::{self, File},
    io::Write,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Stdio,
};
use ta_core::config::{
    profiles::{self, error},
    projects::{Bytes, Error},
};

fn read_profile(p: &Path) -> Result<Bytes, Error> {
    fs::read(p).map_err(|e| {
        let err = io_error(p, e);
        error(
            &[b"cannot read ", err.stderr.strip_suffix(b"\n").unwrap()].concat(),
            err.code,
        )
    })
}

fn validate(data: &[u8]) -> Result<(), Error> {
    let exe = Path::new("tmux-agents-chain-profile");
    let mut child = crate::self_exe::self_exe("tmux-agents-chain-profile")
        .arg("--validate-rows")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| io_error(exe, e))?;
    let result = child.stdin.take().unwrap().write_all(data);
    let status = child.wait().map_err(|e| io_error(exe, e))?;
    if !status.success() {
        return Err(error(
            b"agent validation failed",
            status.code().unwrap_or(255) as u8,
        ));
    }
    result.map_err(|e| io_error(exe, e))
}

fn check_name(name: &[u8]) -> Result<(), Error> {
    if profiles::valid(name) {
        Ok(())
    } else {
        Err(error(b"invalid profile name", 255))
    }
}

pub(crate) fn catalog(argv: &[Bytes]) -> Result<Bytes, Error> {
    let Some((cmd, args)) = argv.split_first() else {
        return Err(error(b"unknown catalog command", 255));
    };
    let cmd = cmd.as_slice();
    let arity = match cmd {
        b"list" | b"default" | b"default-clear" => 0,
        b"show" | b"select" | b"delete" | b"default-set" => 1,
        b"save" => 2,
        _ => return Err(error(b"unknown catalog command", 255)),
    };
    if args.len() != arity && !(cmd == b"select" && args.is_empty()) {
        return Err(error(b"wrong number of arguments", 255));
    }
    let name = if let Some(n) = args.first() {
        check_name(n)?;
        n.as_slice()
    } else {
        b""
    };
    let dir = profile_dir()?;
    let data = if cmd == b"save" {
        let input = if args[1] == b"-" {
            stdin()?
        } else {
            read_profile(path(&args[1]))?
        };
        profiles::rows(&input)?
    } else {
        Bytes::new()
    };
    let writing = matches!(cmd, b"save" | b"delete" | b"default-set" | b"default-clear");
    if writing {
        fs::create_dir_all(&dir).map_err(|e| io_error(&dir, e))?
    } else if !dir.is_dir() {
        if matches!(cmd, b"list" | b"default") || (cmd == b"select" && name.is_empty()) {
            return Ok(Bytes::new());
        }
        return Err(error(b"profile does not exist", 2));
    }
    // Readers and writers share the directory inode, including during validation.
    let lock = File::open(&dir).map_err(|e| io_error(&dir, e))?;
    if writing {
        lock.lock()
    } else {
        lock.lock_shared()
    }
    .map_err(|e| io_error(&dir, e))?;
    transaction(&dir, cmd, name, data)
}

/// `${XDG_CONFIG_HOME:-$HOME/.config}/tmux-agents/chain-profiles`.
fn profile_dir() -> Result<PathBuf, Error> {
    let config = match env::var_os("XDG_CONFIG_HOME").filter(|s| !s.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => {
            let mut home = env::var_os("HOME").ok_or_else(|| error(b"HOME is unset", 255))?;
            home.push("/.config");
            home.into()
        }
    };
    Ok(config.join("tmux-agents/chain-profiles"))
}

/// The locked catalog directory and the profile names in it.
struct Catalog<'a> {
    dir: &'a Path,
    names: Vec<Bytes>,
    default: PathBuf,
}

/// What a default lookup leaves: a finished answer, or the profile to use.
enum Step {
    Done(Bytes),
    Use(Bytes),
}

/// Whether profiles are saved as JSON: the state is format 2.
fn json_layout() -> bool {
    ta_store::state_version::writes_new()
}

/// Where a validated profile is saved, the other layout's file that goes,
/// and the bytes: the TSV as given, or its JSON object (`json`).
fn saved(
    tsv: PathBuf,
    json_path: PathBuf,
    data: &[u8],
    json: bool,
) -> Result<(PathBuf, PathBuf, Bytes), Error> {
    if !json {
        return Ok((tsv, json_path, data.to_vec()));
    }
    let converted = ta_store::convert::profile(data).map_err(|e| {
        let text = e.trim_end();
        error(
            text.strip_prefix("chain-profile: ")
                .unwrap_or(text)
                .as_bytes(),
            1,
        )
    })?;
    Ok((json_path, tsv, converted.value))
}

fn remove(p: &Path) -> Result<(), Error> {
    fs::remove_file(p).map_err(|e| io_error(p, e))
}

fn transaction(dir: &Path, cmd: &[u8], name: &[u8], data: Bytes) -> Result<Bytes, Error> {
    // Legacy lookup status before the first file read.
    let mut code = if cfg!(target_os = "macos") {
        libc::ENOTTY as u8
    } else {
        255
    };
    let catalog = Catalog::open(dir)?;
    let current;
    let mut name = name;
    match cmd {
        b"list" => return Ok(catalog.listing()),
        b"default-clear" => {
            if catalog.default.exists() {
                remove(&catalog.default)?
            }
            return Ok(Bytes::new());
        }
        b"default" | b"delete" | b"select" if cmd != b"select" || name.is_empty() => {
            match catalog.by_default(cmd, name, code)? {
                Step::Done(out) => return Ok(out),
                Step::Use(n) => current = n,
            }
            name = &current;
            code = 255;
        }
        _ => (),
    }
    if cmd == b"save" {
        catalog.save(name, &data, code)
    } else {
        catalog.apply(cmd, name, code)
    }
}

impl<'a> Catalog<'a> {
    fn open(dir: &'a Path) -> Result<Self, Error> {
        let mut names = Vec::new();
        for entry in fs::read_dir(dir).map_err(|e| io_error(dir, e))? {
            let file = entry.map_err(|e| io_error(dir, e))?.file_name();
            let file = file.as_bytes();
            let stem = file.strip_suffix(b".tsv").or(file.strip_suffix(b".json"));
            if let Some(n) = stem.filter(|n| profiles::valid(n) && !names.contains(&n.to_vec())) {
                names.push(n.to_vec())
            }
        }
        Ok(Self {
            dir,
            names,
            default: dir.join("default"),
        })
    }

    /// The profile's TSV, what format 1 state saves.
    fn file(&self, n: &[u8]) -> PathBuf {
        self.dir.join(path(&[n, b".tsv"].concat()))
    }

    /// The profile in the 4.0 format, which readers prefer when present.
    fn json(&self, n: &[u8]) -> PathBuf {
        self.dir.join(path(&[n, b".json"].concat()))
    }

    fn source(&self, n: &[u8]) -> PathBuf {
        let json = self.json(n);
        if json.is_file() {
            json
        } else {
            self.file(n)
        }
    }

    fn has(&self, name: &[u8]) -> bool {
        self.names.iter().any(|n| n == name)
    }

    fn listing(&self) -> Bytes {
        let mut names = self.names.clone();
        names.sort();
        names
            .into_iter()
            .flat_map(|mut n| {
                n.push(b'\n');
                n
            })
            .collect()
    }

    /// `default`, `delete` and a bare `select`, which read the default.
    fn by_default(&self, cmd: &[u8], name: &[u8], code: u8) -> Result<Step, Error> {
        if cmd == b"delete" && !self.has(name) {
            return Err(error(
                &[b"profile '", name, b"' does not exist"].concat(),
                code,
            ));
        }
        let current = if self.default.exists() {
            let mut n = read_profile(&self.default)?;
            if n.last() == Some(&b'\n') {
                n.pop();
            }
            check_name(&n)?;
            n
        } else {
            Bytes::new()
        };
        if cmd == b"delete" {
            if name == current {
                return Err(error(
                    b"cannot delete the default profile; clear or change the default first",
                    255,
                ));
            }
            for p in [self.file(name), self.json(name)] {
                if p.exists() {
                    remove(&p)?;
                }
            }
            return Ok(Step::Done(Bytes::new()));
        }
        if current.is_empty() {
            return Ok(Step::Done(current));
        }
        if cmd == b"default" {
            return Ok(Step::Done([current.as_slice(), b"\n"].concat()));
        }
        Ok(Step::Use(current))
    }

    fn save(&self, name: &[u8], data: &[u8], code: u8) -> Result<Bytes, Error> {
        if let Some(other) = self
            .names
            .iter()
            .find(|n| n.eq_ignore_ascii_case(name) && n.as_slice() != name)
        {
            return Err(error(
                &[b"case-only collision with '", other.as_slice(), b"'"].concat(),
                code,
            ));
        }
        validate(data)?;
        let (target, stale, bytes) = saved(self.file(name), self.json(name), data, json_layout())?;
        publish(&target, &bytes, None)?;
        if stale.exists() {
            remove(&stale)?;
        }
        Ok([name, b"\n"].concat())
    }

    /// `show`, `select` and `default-set` of an existing profile.
    fn apply(&self, cmd: &[u8], name: &[u8], code: u8) -> Result<Bytes, Error> {
        if !self.has(name) {
            return Err(error(
                &[
                    b"profile '",
                    name,
                    b"' does not exist (names are case-sensitive)",
                ]
                .concat(),
                code,
            ));
        }
        let header = [name, b"\n"].concat();
        let data = profiles::rows(&profiles::old_rows(read_profile(&self.source(name))?))?;
        if cmd == b"show" {
            return Ok(data);
        }
        if cmd == b"select" {
            return Ok([header, data].concat());
        }
        validate(&data)?;
        publish(&self.default, &header, None)?;
        Ok(header)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROWS: &[u8] = b"main\tclaude\t\ndesigner\tclaude\t\ninterface\tclaude\t\n\
worker\tcodex\t--x\nreviewer\tclaude\t\nrunner\tclaude\t\nresearcher\tclaude\t\n";

    #[test]
    fn format_two_profiles_save_as_json_and_drop_the_tsv() {
        let (tsv, json) = (PathBuf::from("p.tsv"), PathBuf::from("p.json"));
        let (target, stale, bytes) = saved(tsv.clone(), json.clone(), ROWS, false).unwrap();
        assert_eq!(
            (target, stale, bytes.as_slice()),
            (tsv.clone(), json.clone(), ROWS)
        );
        let (target, stale, bytes) = saved(tsv.clone(), json.clone(), ROWS, true).unwrap();
        assert_eq!((target, stale), (json, tsv));
        assert!(bytes.starts_with(b"{"));
        let read = profiles::rows(&profiles::old_rows(bytes)).unwrap();
        assert_eq!(read, profiles::rows(ROWS).unwrap());
    }
}
