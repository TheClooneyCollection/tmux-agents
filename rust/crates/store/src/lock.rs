//! Locks stay on the original inode until the returned file is closed.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::{fs::DirBuilderExt, io::AsRawFd},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(5);
#[derive(Clone, Copy)]
pub enum Mode {
    Shared,
    Exclusive,
}

fn acquire(file: &File, path: &Path, mode: Mode, timeout: Option<Duration>) -> io::Result<()> {
    let flag = match mode {
        Mode::Shared => libc::LOCK_SH,
        Mode::Exclusive => libc::LOCK_EX,
    };
    let start = Instant::now();
    loop {
        // SAFETY: the borrowed file owns this descriptor throughout the syscall.
        if unsafe { libc::flock(file.as_raw_fd(), flag | libc::LOCK_NB) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::WouldBlock || timeout.is_none() {
            return Err(error);
        }
        if start.elapsed() >= timeout.unwrap() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("lock timeout after 5 seconds: {}", path.display()),
            ));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn open(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

pub fn locked(path: &Path, wait: bool) -> io::Result<File> {
    if let Some(dir) = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty() && !p.is_dir())
    {
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent)?;
        }
        match fs::DirBuilder::new().mode(0o700).create(dir) {
            Err(_) if dir.is_dir() => (),
            result => result?,
        }
    }
    let file = open(path)?;
    acquire(&file, path, Mode::Exclusive, wait.then_some(TIMEOUT))?;
    Ok(file)
}

pub fn identity_lock_fd(file: &File, path: &Path, mode: Mode) -> io::Result<()> {
    acquire(file, path, mode, Some(TIMEOUT)).map_err(holder_error)
}

fn holder_error(error: io::Error) -> io::Error {
    if error.kind() == io::ErrorKind::TimedOut {
        io::Error::new(error.kind(), format!("{error} (holder PID unavailable)"))
    } else {
        error
    }
}

/// Shell with_lock writes its PID only after acquisition. WouldBlock maps to exit 75.
pub fn with_lock(path: &Path, blocking: bool) -> io::Result<File> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut file = open(path)?;
    acquire(&file, path, Mode::Exclusive, blocking.then_some(TIMEOUT)).map_err(holder_error)?;
    file.set_len(0)?;
    writeln!(file, "{}", std::process::id())?;
    keep_across_exec(&file)?;
    Ok(file)
}

/// Clear `FD_CLOEXEC` so children inherit the lock, like Perl's raised `$^F`
/// or a shell's `exec 9>>lock`.
pub fn keep_across_exec(file: &File) -> io::Result<()> {
    // SAFETY: the borrowed file owns this descriptor throughout the syscall.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[derive(Debug)]
pub struct DirectoryLock(PathBuf);
impl Drop for DirectoryLock {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}

pub fn directory_lock(path: &Path, wait: bool) -> io::Result<DirectoryLock> {
    retry_directory(path, wait, thread::sleep)
}
pub fn writer(directory: &Path) -> io::Result<DirectoryLock> {
    directory_lock(&directory.join(".lock"), true)
}

fn retry_directory(
    path: &Path,
    wait: bool,
    mut sleep: impl FnMut(Duration),
) -> io::Result<DirectoryLock> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    for attempt in 0..=20 {
        if fs::create_dir(path).is_ok() {
            return Ok(DirectoryLock(path.to_owned()));
        }
        if !wait || attempt == 20 {
            break;
        }
        sleep(Duration::from_millis(100));
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        path.display().to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Read,
        process::{Command, Stdio},
    };
    fn cloexec(file: &File) -> bool {
        // SAFETY: the borrowed file owns this descriptor throughout the syscall.
        let flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFD) };
        flags & libc::FD_CLOEXEC != 0
    }
    fn python_holder(path: &Path) -> std::process::Child {
        let guard = locked(path, true).unwrap();
        assert!(cloexec(&guard));
        let mut python = Command::new("python3");
        python
            .args([
                "-S",
                "-c",
                r#"import fcntl,sys
f=open(sys.argv[1],"a")
try: fcntl.flock(f,fcntl.LOCK_EX|fcntl.LOCK_NB)
except BlockingIOError: sys.exit(75)
print("!",flush=True)
sys.stdin.read()"#,
            ])
            .arg(path);
        assert_eq!(python.status().unwrap().code(), Some(75));
        // A concurrent fork can retain the open description until exec.
        // Unlock it explicitly so the next nonblocking take cannot race exec.
        guard.unlock().unwrap();
        drop(guard);
        let mut child = python
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdout.take().unwrap().read_exact(&mut [0]).unwrap();
        child
    }

    #[test]
    fn python_interop() {
        let path = std::env::temp_dir().join(format!("ta-flock-{}", std::process::id()));
        let _ = fs::remove_file(&path); // a killed run's leftover under a reused pid
        let mut child = python_holder(&path);
        assert_eq!(
            locked(&path, false).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        let file = open(&path).unwrap();
        let start = Instant::now();
        let short = Duration::from_millis(20);
        assert_eq!(TIMEOUT, Duration::from_secs(5));
        assert_eq!(
            acquire(&file, &path, Mode::Exclusive, Some(short))
                .unwrap_err()
                .kind(),
            io::ErrorKind::TimedOut
        );
        assert!(start.elapsed() >= short);
        assert!(child.wait().unwrap().success());
        identity_lock_fd(&file, &path, Mode::Shared).unwrap();
        let second = open(&path).unwrap();
        acquire(&second, &path, Mode::Shared, None).unwrap();
        assert_eq!(
            with_lock(&path, false).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        // Model a concurrent fork retaining both shared descriptions past drop.
        let inherited = (file.try_clone().unwrap(), second.try_clone().unwrap());
        file.unlock().unwrap();
        second.unlock().unwrap();
        drop((file, second));
        let guard = with_lock(&path, false).unwrap();
        drop(inherited);
        assert!(!cloexec(&guard));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{}\n", std::process::id())
        );
        drop(guard);
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn directory_retries() {
        let dir = std::env::temp_dir().join(format!("ta-mission-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir); // a killed run's leftover under a reused pid
        let guard = writer(&dir).unwrap();
        let mut elapsed = Duration::ZERO;
        let err = retry_directory(&dir.join(".lock"), true, |d| elapsed += d).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert_eq!(elapsed, Duration::from_secs(2));
        drop(guard);
        drop(writer(&dir).unwrap());
        fs::remove_dir(dir).unwrap();
    }
}
