use crate::{fallback, units::Outcome};
use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};
use ta_core::config::{
    chain,
    profiles::{self, error},
    projects::{self, Bytes, Error, Paths},
    sequence,
};
use ta_store::atomic::{replace, ReplaceError};

type Output = Result<(u8, Bytes), Error>;

fn path(b: &[u8]) -> &Path {
    Path::new(OsStr::from_bytes(b))
}

fn io_error(p: &Path, e: io::Error) -> Error {
    let code = e.raw_os_error().unwrap_or(255) as u8;
    let msg = e.to_string();
    let reason = msg.split(" (os error ").next().unwrap();
    Error {
        code,
        stderr: [p.as_os_str().as_bytes(), b": ", reason.as_bytes(), b"\n"].concat(),
    }
}

fn publish(p: &Path, data: &[u8], mode: Option<u32>) -> Result<(), Error> {
    replace(p, data, None, mode).map_err(|e| match e {
        ReplaceError::TemporaryRecordError(e) | ReplaceError::Io(e) => io_error(p, e),
    })
}

fn stdin() -> Result<Bytes, Error> {
    let mut buf = Bytes::new();
    io::stdin()
        .read_to_end(&mut buf)
        .map_err(|e| io_error(Path::new("None"), e))?;
    Ok(buf)
}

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

fn project(args: &[Bytes]) -> Output {
    let [mode, source, target, args @ ..] = args else {
        return Err(Error {
            code: 255,
            stderr: b"project config: missing arguments\n".to_vec(),
        });
    };
    let dest = path(target);
    let mode = mode.as_slice();
    let _lock;
    let mut src = source;
    if !matches!(mode, b"list" | b"records" | b"diff") {
        if let Some(dir) = dest.parent() {
            fs::create_dir_all(dir).map_err(|e| io_error(dir, e))?
        }
        let name = [target.as_slice(), b".lock"].concat();
        let p = path(&name);
        _lock = OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
            .map_err(|e| io_error(p, e))?;
        _lock.lock().map_err(|e| io_error(p, e))?;
        if dest.is_file() {
            src = target
        }
    }
    let p = path(src);
    let exists = p.is_file();
    let original = if exists {
        fs::read(p).map_err(|e| io_error(p, e))?
    } else {
        Bytes::new()
    };
    let mut lines = projects::split_lines(&original);
    let home = env::var_os("HOME").unwrap_or_default();
    let paths = Paths {
        home: home.as_bytes(),
        is_dir: &|b| path(b).is_dir(),
        realpath: &realpath,
    };
    let mut stderr = Bytes::new();
    let rows = projects::parse_projects(&lines, src, &paths, &mut stderr);
    let _ = io::stderr().write_all(&stderr);
    let rows = rows.map_err(|code| Error {
        code,
        stderr: Bytes::new(),
    })?;
    match mode {
        b"list" => return Ok((0, projects::list(&lines, args, exists)?)),
        b"records" => return Ok((0, projects::records(&rows))),
        b"diff" | b"live" => {
            let [session, dir, ..] = args else {
                return Err(Error {
                    code: 255,
                    stderr: b"live snapshot requires session and records directory\n".to_vec(),
                });
            };
            let mut backend = Live(path(dir));
            if mode == b"diff" {
                return sequence::diff(&mut backend, &paths, &rows, src, session, args.len() > 2);
            }
            lines = sequence::snapshot(&mut backend, &paths, &lines, &rows, session)?;
            if dest.is_file() && lines.concat() == original {
                return Ok((0, Bytes::new()));
            }
        }
        _ => {
            let output =
                projects::edit(mode, &mut lines, &rows, args, &paths).map_err(|mut e| {
                    if !exists && e.code == 255 {
                        e.code = 2
                    }
                    e
                })?;
            let Some(data) = output else {
                return Ok((0, Bytes::new()));
            };
            let _ = io::stdout().write_all(&data);
        }
    }
    let permissions = if exists {
        Some(p.metadata().map_err(|e| io_error(p, e))?.mode() & 0o777)
    } else {
        None
    };
    publish(dest, &lines.concat(), permissions)?;
    Ok((0, Bytes::new()))
}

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
    let exe = fallback::bin_dir().join("tmux-agents-chain-profile");
    let mut child = Command::new(&exe)
        .arg("--validate-rows")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| io_error(&exe, e))?;
    let result = child.stdin.take().unwrap().write_all(data);
    let status = child.wait().map_err(|e| io_error(&exe, e))?;
    if !status.success() {
        return Err(error(
            b"agent validation failed",
            status.code().unwrap_or(255) as u8,
        ));
    }
    result.map_err(|e| io_error(&exe, e))
}

fn check_name(name: &[u8]) -> Result<(), Error> {
    if profiles::valid(name) {
        Ok(())
    } else {
        Err(error(b"invalid profile name", 255))
    }
}

fn catalog(argv: &[Bytes]) -> Result<Bytes, Error> {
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
    let config = match env::var_os("XDG_CONFIG_HOME").filter(|s| !s.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => {
            let mut home = env::var_os("HOME").ok_or_else(|| error(b"HOME is unset", 255))?;
            home.push("/.config");
            home.into()
        }
    };
    let dir = config.join("tmux-agents/chain-profiles");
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

fn transaction(dir: &Path, cmd: &[u8], name: &[u8], data: Bytes) -> Result<Bytes, Error> {
    // Legacy lookup status before the first file read.
    let mut code = if cfg!(target_os = "macos") {
        libc::ENOTTY as u8
    } else {
        255
    };
    let mut names = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| io_error(dir, e))? {
        let file = entry.map_err(|e| io_error(dir, e))?.file_name();
        if let Some(n) = file
            .as_bytes()
            .strip_suffix(b".tsv")
            .filter(|n| profiles::valid(n))
        {
            names.push(n.to_vec())
        }
    }
    let default = dir.join("default");
    let remove = |p: &Path| fs::remove_file(p).map_err(|e| io_error(p, e));
    let file = |n: &[u8]| dir.join(path(&[n, b".tsv"].concat()));
    let current;
    let mut name = name;
    match cmd {
        b"list" => {
            names.sort();
            return Ok(names
                .into_iter()
                .flat_map(|mut n| {
                    n.push(b'\n');
                    n
                })
                .collect());
        }
        b"default-clear" => {
            if default.exists() {
                remove(&default)?
            }
            return Ok(Bytes::new());
        }
        b"default" | b"delete" | b"select" if cmd != b"select" || name.is_empty() => {
            if cmd == b"delete" && !names.iter().any(|n| n == name) {
                return Err(error(
                    &[b"profile '", name, b"' does not exist"].concat(),
                    code,
                ));
            }
            current = if default.exists() {
                let mut n = read_profile(&default)?;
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
                remove(&file(name))?;
                return Ok(Bytes::new());
            }
            if current.is_empty() {
                return Ok(current);
            }
            if cmd == b"default" {
                return Ok([current.as_slice(), b"\n"].concat());
            }
            name = &current;
            code = 255;
        }
        _ => (),
    }
    let p = file(name);
    let header = [name, b"\n"].concat();
    if cmd == b"save" {
        if let Some(other) = names
            .iter()
            .find(|n| n.eq_ignore_ascii_case(name) && n.as_slice() != name)
        {
            return Err(error(
                &[b"case-only collision with '", other.as_slice(), b"'"].concat(),
                code,
            ));
        }
        validate(&data)?;
        publish(&p, &data, None)?;
    } else {
        if !names.iter().any(|n| n == name) {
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
        let data = profiles::rows(&read_profile(&p)?)?;
        if cmd == b"show" {
            return Ok(data);
        }
        if cmd == b"select" {
            return Ok([header, data].concat());
        }
        validate(&data)?;
        publish(&default, &header, None)?;
    }
    Ok(header)
}

fn dispatch(action: &[u8], args: &[Bytes]) -> Output {
    let out = match action {
        b"project" => return project(args),
        b"profile" => catalog(args)?,
        b"process" => {
            let (model, sid) = chain::process_fields(&stdin()?);
            [model.as_slice(), b"|", &sid, b"\n"].concat()
        }
        _ => {
            let mut fields = chain::parse(action, args).map_err(|msg| Error {
                code: 1,
                stderr: [b"tmux-agents-", action, b": ", &msg, b"\n"].concat(),
            })?;
            fields.extend([b"ok".to_vec(), Bytes::new()]);
            fields.join(&0)
        }
    };
    Ok((0, out))
}

pub fn run(args: &[OsString]) -> Outcome {
    let Some((action, args)) = args.split_first() else {
        return Some(ExitCode::FAILURE);
    };
    let args: Vec<_> = args.iter().map(|s| s.as_bytes().to_vec()).collect();
    Some(match dispatch(action.as_bytes(), &args) {
        Ok((code, data)) => {
            let _ = io::stdout().write_all(&data);
            ExitCode::from(code)
        }
        Err(e) => {
            let _ = io::stderr().write_all(&e.stderr);
            ExitCode::from(e.code)
        }
    })
}

#[test]
fn raw_chain_caller() {
    let args = [b"main".to_vec(), b"--from".to_vec(), b"x\xff".to_vec()];
    let (code, data) = dispatch(b"chain-config", &args).unwrap();
    assert_eq!(code, 0);
    assert_eq!(data, b"query\0main\0x\xff\x000\x000\0ok\0");
}
