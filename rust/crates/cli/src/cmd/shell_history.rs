mod rows;

use super::shell_run::{traps, SIGNAL};
use crate::units::Outcome;
use rows::{read_rows, valid};
use std::sync::atomic::Ordering;
use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, OpenOptions},
    io::{self, IsTerminal, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

pub(super) struct Temp(pub PathBuf);
impl Temp {
    pub fn new(kind: &str) -> Result<Self, String> {
        let path = env::temp_dir().join(format!("tmux-shell-{kind}.XXXXXX"));
        let out = Command::new("mktemp")
            .arg("-d")
            .arg(path)
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err("cannot create temporary directory".into());
        }
        Ok(Self(PathBuf::from(OsStr::from_bytes(
            out.stdout.strip_suffix(b"\n").unwrap_or(&out.stdout),
        ))))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct Options {
    shell: OsString,
    file: Option<PathBuf>,
    output: Option<PathBuf>,
    pick: bool,
}
pub fn run(args: &[OsString]) -> Outcome {
    let mut o = Options::default();
    // This standalone helper also runs fish and fzf with a private umask.
    unsafe {
        libc::umask(0o077);
    }
    let result = history(&mut o, args);
    traps(false);
    if SIGNAL.load(Ordering::Relaxed) != 0 {
        return Some(ExitCode::FAILURE);
    }
    if let Err(msg) = result {
        if !msg.is_empty() {
            eprintln!("tmux-shell-history: {msg}");
            if o.pick && io::stdin().is_terminal() && io::stderr().is_terminal() {
                eprint!("Press Enter to close. ");
                let _ = io::stdin().read_line(&mut String::new());
            }
        }
        return Some(ExitCode::FAILURE);
    }
    Some(ExitCode::SUCCESS)
}
fn history(o: &mut Options, args: &[OsString]) -> Result<(), String> {
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut parts = arg.as_bytes().splitn(2, |&b| b == b'=');
        let key = OsStr::from_bytes(parts.next().unwrap()).to_string_lossy();
        let mut value = || {
            parts
                .next()
                .map(OsStr::from_bytes)
                .or_else(|| args.next().map(OsString::as_os_str))
        };
        match key.as_ref() {
            "--shell" => o.shell = value().ok_or("--shell needs a shell")?.into(),
            "--history-file" => o.file = Some(value().ok_or("--history-file needs a file")?.into()),
            "--output" => o.output = Some(value().ok_or("--output needs a file")?.into()),
            "--pick" if arg == "--pick" => o.pick = true,
            "-h" | "--help" if arg == key.as_ref() => {
                println!("usage: tmux-shell-history --shell SHELL [--history-file FILE] [--pick --output FILE]\nEnter: history / new query. Alt-Enter: query. Esc: cancel.");
                return Ok(());
            }
            _ => return Err(format!("unknown option: {}", arg.to_string_lossy())),
        }
    }
    if o.shell.is_empty() {
        return Err("--shell is required".into());
    }
    if o.pick && o.output.is_none() {
        return Err("--pick requires --output".into());
    }
    if !o.pick && o.output.is_some() {
        return Err("--output requires --pick".into());
    }
    let tmp = Temp::new("history")?;
    traps(true);
    let kind = o.shell.as_bytes().rsplit(|&b| b == b'/').next().unwrap();
    let rows = match kind {
        b"fish" => fish(o, &tmp.0)?,
        b"bash" | b"zsh" => read_rows(o, kind == b"bash"),
        _ => vec![],
    };
    if let Some(dest) = &o.output {
        return pick(&rows, dest, &tmp.0);
    }
    io::stdout().write_all(&rows).map_err(|e| e.to_string())
}
fn fish(o: &Options, tmp: &Path) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new(&o.shell);
    if let Some(file) = &o.file {
        let data = tmp.join("data");
        let dir = data.join("fish");
        fs::create_dir_all(&dir).map_err(|_| "cannot prepare fish history")?;
        if file.is_file() && fs::File::open(file).is_ok() {
            fs::copy(file, dir.join("tmux_agents_history_history"))
                .map_err(|_| "cannot copy fish history")?;
        }
        cmd.env("XDG_CONFIG_HOME", tmp.join("config"))
            .env("XDG_DATA_HOME", data)
            .env("fish_history", "tmux_agents_history")
            .arg("--no-config");
    } else if env::var_os("fish_history").is_some_and(|s| s.is_empty()) {
        return Ok(vec![]);
    }
    let out = cmd
        .args(["-c", "history --null"])
        .stdin(Stdio::inherit())
        .output()
        .map_err(|e| format!("cannot read fish history: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "cannot read fish history: {}",
            String::from_utf8_lossy(&out.stderr).trim_end_matches('\n')
        ));
    }
    Ok(out.stdout)
}
fn pick(rows: &[u8], dest: &Path, tmp: &Path) -> Result<(), String> {
    let path = tmp.join("rows");
    fs::write(&path, rows).map_err(|_| "cannot read shell history")?;
    let out = Command::new("fzf")
        .env_remove("FZF_DEFAULT_OPTS")
        .env_remove("FZF_DEFAULT_OPTS_FILE")
        .args([
            "--read0",
            "--print0",
            "--print-query",
            "--expect=alt-enter",
            "--no-multi",
            "--no-sort",
            "--bind=enter:accept-or-print-query",
            "--prompt=Command> ",
            "--header=Enter: history / new query | Alt-Enter: query | Esc: cancel",
        ])
        .stdin(fs::File::open(path).map_err(|_| "cannot read shell history")?)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|_| "fzf is required to pick a command.")?;
    if SIGNAL.load(Ordering::Relaxed) != 0 {
        return Err(String::new());
    }
    let command = selection(&out.stdout, out.status.code()).ok_or("")?;
    let error = |action: &str, e: io::Error| {
        eprintln!(
            "tmux-shell-history: cannot {action} selection: {}",
            e.to_string().split(" (os error").next().unwrap()
        );
        String::new()
    };
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(dest)
        .map_err(|e| error("write", e))?;
    file.set_permissions(fs::Permissions::from_mode(0o600))
        .map_err(|e| error("protect", e))?;
    file.set_len(0).map_err(|e| error("truncate", e))?;
    file.write_all(command).map_err(|e| error("write", e))
}
fn selection(bytes: &[u8], code: Option<i32>) -> Option<&[u8]> {
    let fields: Vec<_> = bytes.strip_suffix(&[0])?.split(|&b| b == 0).collect();
    let key = fields.get(1).copied().unwrap_or_default();
    if fields.len() > 3
        || !matches!(key, b"" | b"alt-enter")
        || !(code == Some(0) || code == Some(1) && key == b"alt-enter")
    {
        return None;
    }
    let selected = fields
        .get(2)
        .copied()
        .filter(|s| !s.is_empty() && key.is_empty())
        .unwrap_or(fields[0]);
    valid(selected).then_some(selected)
}

#[test]
fn selection_requires_complete_valid_fields() {
    assert_eq!(selection(b"q\0\0\xff\n\0", Some(0)), Some(&b"\xff\n"[..]));
    assert_eq!(selection(b"q\0alt-enter\0", Some(1)), Some(&b"q"[..]));
    for bytes in [
        b"q\0\0bad".as_slice(),
        b"q\0\0ok\0extra\0",
        b"q\0unknown\0",
        b" \t\0",
    ] {
        assert_eq!(selection(bytes, Some(0)), None);
    }
}
