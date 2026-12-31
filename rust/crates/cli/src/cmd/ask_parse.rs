//! The `fixture ask-parse` test driver, plus the message input readers `bin/tmux-ask` uses (`bin/lib.sh`
//! `stdin_has_data`, `read_message_stdin`, `read_message_file`).

use std::{
    ffi::CString,
    fs::File,
    io::{self, Read},
    os::unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::Path,
    time::{Duration, Instant},
};

/// The `fixture ask-parse` driver of tests/ask-parse.sh.
#[cfg(feature = "test-units")]
pub mod unit {
    use crate::cmd::ask::parse::parse_ask;
    use crate::units::Outcome;
    use std::{
        env,
        ffi::OsString,
        io::{self, Write},
        os::unix::ffi::OsStrExt,
        process::ExitCode,
    };
    use ta_core::message::ask_token;

    /// Prints NUL-framed fields for `bin/tmux-ask`, or `tmux-ask: ERROR` on
    /// stderr with status 1, like `sys.exit(f'tmux-ask: {error}')`.
    pub fn run(args: &[OsString]) -> Outcome {
        let bytes: Vec<&[u8]> = args.iter().map(|a| a.as_bytes()).collect();
        let candidate = env::var_os("TMUX_ASK_MCP_ID");
        let candidate = candidate.as_ref().and_then(|c| c.to_str());
        let parsed = parse_ask(&bytes, |note| eprintln!("{note}"), || ask_token(candidate));
        Some(match parsed {
            Ok(ask) => {
                let mut out = io::stdout().lock();
                if out
                    .write_all(&ask.encode())
                    .and_then(|_| out.flush())
                    .is_err()
                {
                    return Some(ExitCode::from(1));
                }
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("tmux-ask: {error}");
                ExitCode::from(1)
            }
        })
    }
}

/// The `--message-file` size limit in bytes.
pub const MESSAGE_FILE_LIMIT: u64 = 1_048_576;

/// A refused message input. `prefixed` errors come from bash `die`
/// (`tmux-ask: TEXT`, status 1). The others come from the embedded Perl
/// `die`: bare `TEXT` and the status Perl exits with, which is its `errno`
/// at the time, or 255 when that is zero.
#[derive(Debug, PartialEq, Eq)]
pub struct InputError {
    pub text: String,
    pub prefixed: bool,
    pub status: u8,
}

impl InputError {
    fn die(text: &str) -> Self {
        Self {
            text: text.into(),
            prefixed: true,
            status: 1,
        }
    }
    fn perl(text: String, status: u8) -> Self {
        Self {
            text,
            prefixed: false,
            status,
        }
    }
    fn perl_os(text: &str, error: &io::Error) -> Self {
        let code = error.raw_os_error().unwrap_or(0);
        Self::perl(
            text.into(),
            u8::try_from(code).ok().filter(|&c| c != 0).unwrap_or(255),
        )
    }
    /// The stderr line, with the command name for prefixed errors.
    pub fn message(&self, command: &str) -> String {
        if self.prefixed {
            format!("{command}: {}\n", self.text)
        } else {
            format!("{}\n", self.text)
        }
    }
}

/// Perl's `errno` after a successful `stat` on its pipe stdout: the
/// `ENOTTY` its start-up left behind, as measured on macOS.
const PERL_LEFTOVER: u8 = libc::ENOTTY as u8;

/// `read_message_file`: one bounded text file, bytes kept literally.
pub fn read_message_file(path: &Path) -> Result<Vec<u8>, InputError> {
    check_message_path(path)?;
    // Validate the one opened inode, so a concurrent path replacement cannot
    // bypass the symlink or size checks.
    let mut file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| InputError::perl_os("--message-file is not readable", &e))?;
    let meta = file
        .metadata()
        .map_err(|e| InputError::perl_os("--message-file is not readable", &e))?;
    if !meta.file_type().is_file() {
        return Err(InputError::perl(
            "--message-file must name a regular file".into(),
            PERL_LEFTOVER,
        ));
    }
    if meta.len() > MESSAGE_FILE_LIMIT {
        return Err(InputError::perl(too_big(), PERL_LEFTOVER));
    }
    let data = read_bounded(&mut file)?;
    if data.len() as u64 > MESSAGE_FILE_LIMIT {
        return Err(InputError::perl(too_big(), 255));
    }
    if data.contains(&0) {
        return Err(InputError::perl(
            "--message-file must contain text without NUL bytes".into(),
            255,
        ));
    }
    Ok(data)
}

fn too_big() -> String {
    format!("--message-file exceeds the {MESSAGE_FILE_LIMIT}-byte limit")
}

/// The path checks before opening: present, no symlink, a readable file.
fn check_message_path(path: &Path) -> Result<(), InputError> {
    if path.as_os_str().is_empty() {
        return Err(InputError::die("--message-file needs a path"));
    }
    if path
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink())
    {
        return Err(InputError::die("--message-file must not be a symlink"));
    }
    if !path.metadata().is_ok_and(|m| m.is_file()) {
        return Err(InputError::die(
            "--message-file must name an existing regular file",
        ));
    }
    if !readable(path) {
        return Err(InputError::die("--message-file is not readable"));
    }
    Ok(())
}

/// Reads until EOF or just past the limit.
fn read_bounded(file: &mut File) -> Result<Vec<u8>, InputError> {
    let mut data = Vec::new();
    let mut part = vec![0u8; 65536];
    while data.len() as u64 <= MESSAGE_FILE_LIMIT {
        match file.read(&mut part) {
            Ok(0) => break,
            Ok(n) => data.extend_from_slice(&part[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(InputError::perl_os("--message-file could not be read", &e)),
        }
    }
    Ok(data)
}

/// Bash `[ -r PATH ]`: readable with the effective IDs.
fn readable(path: &Path) -> bool {
    let Ok(c) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: c is a valid NUL-terminated path for the duration of the call.
    unsafe { libc::faccessat(libc::AT_FDCWD, c.as_ptr(), libc::R_OK, libc::AT_EACCESS) == 0 }
}

fn poll_stdin(timeout_ms: i32) -> Option<libc::c_short> {
    let mut fd = libc::pollfd {
        fd: 0,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: fd points to one valid pollfd for the duration of the call.
    let ready = unsafe { libc::poll(&mut fd, 1, timeout_ms) };
    (ready > 0).then_some(fd.revents)
}

/// `stdin_has_data`: stdin is not a terminal and one byte is ready now.
/// Never waits for an idle pipe; consumes the byte it finds.
pub fn stdin_has_data() -> bool {
    // SAFETY: isatty has no preconditions.
    if unsafe { libc::isatty(0) } == 1 {
        return false;
    }
    match poll_stdin(0) {
        Some(revents) if revents & libc::POLLNVAL == 0 => {
            let mut byte = 0u8;
            // SAFETY: byte is one writable byte.
            let n = unsafe { libc::read(0, (&mut byte as *mut u8).cast(), 1) };
            n > 0
        }
        _ => false,
    }
}

/// Default hint for [`read_message_stdin`].
pub const STDIN_HINT: &str = "supply positional text or --message-file, or close stdin";

/// `read_message_stdin`: all of stdin within two seconds, trailing newlines
/// kept. A producer that has not closed in time is an error, never a prefix.
pub fn read_message_stdin(hint: &str) -> Result<Vec<u8>, InputError> {
    read_stdin_within(Duration::from_secs(2), hint)
}

fn read_stdin_within(limit: Duration, hint: &str) -> Result<Vec<u8>, InputError> {
    let deadline = Instant::now() + limit;
    let timeout = || {
        InputError::perl(
            format!("stdin timed out after {} seconds; {hint}", limit.as_secs()),
            libc::EINTR as u8,
        )
    };
    let mut data = Vec::new();
    let mut part = vec![0u8; 65536];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(timeout());
        }
        let ms = i32::try_from(left.as_millis().max(1)).unwrap_or(i32::MAX);
        let Some(revents) = poll_stdin(ms) else {
            if Instant::now() >= deadline {
                return Err(timeout());
            }
            continue;
        };
        if revents & libc::POLLNVAL != 0 {
            return Ok(data);
        }
        // SAFETY: part is a writable buffer of part.len() bytes.
        let n = unsafe { libc::read(0, part.as_mut_ptr().cast(), part.len()) };
        match n {
            0 => return Ok(data),
            n if n > 0 => data.extend_from_slice(&part[..n as usize]),
            _ if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => {}
            // Perl's readline gives up on an error with what it has.
            _ => return Ok(data),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ta-ask-parse-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn refused(path: &Path) -> (String, bool, u8) {
        let e = read_message_file(path).unwrap_err();
        (e.text, e.prefixed, e.status)
    }

    #[test]
    fn message_file_rules() {
        let dir = scratch("file");
        let ok = dir.join("ok.txt");
        fs::write(&ok, b"line\n\n\xff\n").unwrap();
        assert_eq!(read_message_file(&ok).unwrap(), b"line\n\n\xff\n");
        let empty = dir.join("empty.txt");
        fs::write(&empty, b"").unwrap();
        assert_eq!(read_message_file(&empty).unwrap(), b"");

        assert_eq!(refused(Path::new("")).0, "--message-file needs a path");
        std::os::unix::fs::symlink(&ok, dir.join("link")).unwrap();
        assert_eq!(
            refused(&dir.join("link")),
            ("--message-file must not be a symlink".into(), true, 1)
        );
        assert_eq!(
            refused(&dir.join("missing")).0,
            "--message-file must name an existing regular file"
        );
        assert_eq!(
            refused(&dir).0,
            "--message-file must name an existing regular file"
        );

        let nul = dir.join("nul.txt");
        fs::write(&nul, b"a\0b").unwrap();
        assert_eq!(
            refused(&nul),
            (
                "--message-file must contain text without NUL bytes".into(),
                false,
                255
            )
        );
        let big = dir.join("big.txt");
        fs::write(&big, vec![b'a'; MESSAGE_FILE_LIMIT as usize + 1]).unwrap();
        assert_eq!(
            refused(&big),
            (
                "--message-file exceeds the 1048576-byte limit".into(),
                false,
                25
            )
        );
        let max = dir.join("max.txt");
        fs::write(&max, vec![b'a'; MESSAGE_FILE_LIMIT as usize]).unwrap();
        assert_eq!(
            read_message_file(&max).unwrap().len(),
            MESSAGE_FILE_LIMIT as usize
        );

        // SAFETY: geteuid has no preconditions.
        if unsafe { libc::geteuid() } != 0 {
            let locked = dir.join("locked.txt");
            fs::write(&locked, b"x").unwrap();
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
            assert_eq!(
                refused(&locked),
                ("--message-file is not readable".into(), true, 1)
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn input_error_messages() {
        assert_eq!(InputError::die("x").message("tmux-ask"), "tmux-ask: x\n");
        assert_eq!(InputError::perl("y".into(), 4).message("tmux-ask"), "y\n");
    }
}
