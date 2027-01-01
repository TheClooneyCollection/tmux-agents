//! Stdout for every command. Rust ignores `SIGPIPE`, so a reader that went
//! away (`CMD | head`) shows up as an `EPIPE` write error; here that error
//! ends the process the way `SIGPIPE` would, silently, status 141.
//!
//! The default action is restored only at the moment stdout fails, never
//! globally: delivery, `mcp`, `run`, `attach` and the board server write to
//! sockets and child pipes and must outlive a closed peer.
//!
//! `println!` and `print!` are banned (`rust/clippy.toml`); use [`outln!`]
//! and [`out!`], [`write`] for bytes, or [`Stdout`] where a writer is needed.

use std::{
    fmt,
    io::{self, Write},
};

/// Writes `bytes` to stdout and flushes. A closed reader ends the process
/// as `SIGPIPE` would; any other error is returned.
pub fn write(bytes: &[u8]) -> io::Result<()> {
    let mut out = io::stdout().lock();
    let printed = out.write_all(bytes).and_then(|()| out.flush());
    if let Err(e) = &printed {
        if e.kind() == io::ErrorKind::BrokenPipe {
            // SAFETY: restoring the default action and raising it ends
            // the process as SIGPIPE would when the reader closed.
            unsafe {
                libc::signal(libc::SIGPIPE, libc::SIG_DFL);
                libc::raise(libc::SIGPIPE);
            }
        }
    }
    printed
}

/// What [`out!`] and [`outln!`] call: the formatted text through [`write`].
/// Other write errors are dropped, as the old `print!` did for a closed
/// stdout descriptor.
pub fn print(args: fmt::Arguments, newline: bool) {
    let mut text = args.to_string();
    if newline {
        text.push('\n');
    }
    let _ = write(text.as_bytes());
}

/// Stdout as an [`io::Write`] for code that takes a writer; every write goes
/// through [`write`].
pub struct Stdout;

impl Write for Stdout {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        write(buf).map(|()| buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// `print!` through [`write`].
macro_rules! out {
    ($($arg:tt)*) => {
        $crate::out::print(format_args!($($arg)*), false)
    };
}

/// `println!` through [`write`].
macro_rules! outln {
    () => {
        $crate::out::print(format_args!(""), true)
    };
    ($($arg:tt)*) => {
        $crate::out::print(format_args!($($arg)*), true)
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stdout_writer_reports_every_byte_written() {
        assert_eq!(Stdout.write(b"").unwrap(), 0);
        assert!(Stdout.flush().is_ok());
    }
}
