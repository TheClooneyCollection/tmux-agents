//! The command record a `tmux-agents shell` run publishes and completes.
use std::{
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, OpenOptionsExt},
        io::AsRawFd,
    },
    path::{Path, PathBuf},
    process,
};
use ta_core::ids::random_hex12;
use ta_store::{paths::Paths, shellcmd};

fn private(path: &Path, data: &[u8]) -> io::Result<()> {
    OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?
        .write_all(data)
}
fn lock(dir: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(dir.join(".lock"))?;
    // Keep the file live until publication (including the startup gate) finishes.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(file)
}
#[derive(Default)]
pub(in crate::cmd) struct Record {
    pub dir: PathBuf,
    pub id: String,
    pub display: OsString,
}
impl Record {
    pub fn create(&mut self, raw: &[u8]) -> io::Result<()> {
        self.dir = shellcmd::commands_dir(&Paths::from_env().sessions_dir());
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)?;
        self.id = format!("c{}", random_hex12()?);
        private(&self.path("command"), raw)?;
        let bytes: Vec<_> = raw
            .iter()
            .map(|&b| if b.is_ascii_control() { b' ' } else { b })
            .collect();
        self.display = OsStr::from_bytes(&bytes).into();
        Ok(())
    }
    fn path(&self, suffix: &str) -> PathBuf {
        self.dir.join(format!("{}.{suffix}", self.id))
    }
    pub fn prepare(
        &self,
        name: &str,
        pane: &str,
        parent: &str,
        label: &str,
        origin: &str,
        cwd: &str,
    ) -> io::Result<()> {
        let mut raw = format!(
            "command_id={}\nname={name}\npane={pane}\nparent={parent}\nparent_name={label}\n\
             origin_window={origin}\ndir={cwd}\ncommand=",
            self.id
        )
        .into_bytes();
        raw.extend(self.display.as_bytes());
        let created = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        writeln!(raw, "\nstatus=running\nexit_code=\ncreated={created}")?;
        private(&self.path("record.tmp"), &shellcmd::on_disk(&raw))
    }
    pub fn publish(&self) -> io::Result<File> {
        let guard = lock(&self.dir)?;
        fs::rename(self.path("record.tmp"), self.path("record"))?;
        Ok(guard)
    }
    pub fn discard(&self) {
        if !self.id.is_empty() {
            for suffix in ["command", "record", "record.tmp"] {
                let _ = fs::remove_file(self.path(suffix));
            }
        }
    }
}
pub(super) fn finish(dir: &Path, id: &str, status: &str, code: i32) -> io::Result<()> {
    let _guard = lock(dir)?;
    let path = dir.join(format!("{id}.record"));
    let Ok(raw) = fs::read(&path).map(ta_core::kv::old_lines) else {
        return Ok(());
    };
    let mut lines: Vec<_> = raw.split(|&b| b == b'\n').collect();
    let status = format!("status={status}");
    let code = format!("exit_code={code}");
    for (key, value) in [("status=", &status), ("exit_code=", &code)] {
        if let Some(line) = lines.iter_mut().find(|l| l.starts_with(key.as_bytes())) {
            // Replace only the first occurrence, retaining every other byte.
            *line = value.as_bytes();
        }
    }
    let tmp = path.with_extension(format!("record.{}", process::id()));
    private(&tmp, &shellcmd::on_disk(&lines.join(&b'\n')))?;
    fs::rename(tmp, path)
}

#[test]
fn completion_preserves_bytes_and_does_not_revive_cleared_records() {
    let tmp = crate::cmd::shell_history::Temp::new("completion-test").unwrap();
    let id = "c0123456789ab";
    let path = tmp.0.join(format!("{id}.record"));
    private(&path, b"command=\xff\nstatus=running\nexit_code=\n").unwrap();
    finish(&tmp.0, id, "failed 7", 7).unwrap();
    assert_eq!(
        fs::read(&path).unwrap(),
        b"command=\xff\nstatus=failed 7\nexit_code=7\n"
    );
    fs::remove_file(&path).unwrap();
    finish(&tmp.0, id, "ok", 0).unwrap();
    assert!(!path.exists());
}
