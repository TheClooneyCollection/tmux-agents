use super::*;
use std::{
    io::Read,
    os::fd::{AsFd, AsRawFd},
    process::Child,
    sync::atomic::{AtomicI32, Ordering},
};

const HINT: &str = "a all missions · d done agents · p active here · c full here · r active everywhere · A projects · ↑↓/jk select · Enter/Space history · q quit";
static SIGNAL: AtomicI32 = AtomicI32::new(0);
extern "C" fn quit(sig: i32) {
    let _ = SIGNAL.compare_exchange(0, sig, Ordering::Relaxed, Ordering::Relaxed);
}
fn check() -> io::Result<()> {
    if SIGNAL.load(Ordering::Relaxed) != 0 {
        Err(io::ErrorKind::Interrupted.into())
    } else {
        Ok(())
    }
}
fn ready(fd: i32, timeout: i32) -> io::Result<bool> {
    let mut p = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    check()?;
    // SAFETY: p is a single live pollfd for the duration of this call.
    let n = unsafe { libc::poll(&mut p, 1, timeout) };
    check()?;
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(n > 0)
}
struct Job(Child, bool);
impl Drop for Job {
    fn drop(&mut self) {
        if self.0.try_wait().is_ok_and(|s| s.is_none()) {
            if self.1 {
                let _ = self.0.kill();
            } else {
                // SAFETY: the direct child has not been reaped.
                unsafe {
                    libc::kill(self.0.id() as i32, libc::SIGTERM);
                }
            }
            let _ = self.0.wait();
        }
    }
}
struct Screen {
    state: String,
    server: Option<Job>,
    hint: String,
    frame: String,
    animate: bool,
    spin: usize,
}
impl Drop for Screen {
    fn drop(&mut self) {
        self.server.take();
        if !self.state.is_empty() {
            let _ = Command::new("stty").arg(&self.state).status();
        }
        let _ = io::stdout().write_all(b"\x1b[?25h");
    }
}

impl Screen {
    fn serve(&mut self, port: &str, c: &Config) -> io::Result<()> {
        let path = format!("{}.error", c.cache);
        let mut server = Job(
            module("board-serve")
                .arg(port)
                .envs([
                    ("BOARD_MISSION_DIR", &c.dir),
                    ("BOARD_PROJECT_CACHE", &c.cache),
                    ("TMUX_AGENTS_PREFIX", &c.prefix),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(fs::File::create(&path)?)
                .spawn()?,
            true,
        );
        let mut pipe = server.0.stdout.take().unwrap();
        let mut line = Vec::new();
        let mut byte = [0];
        loop {
            if !ready(pipe.as_raw_fd(), 100)? {
                continue;
            }
            if pipe.read(&mut byte)? == 0 {
                io::stderr().write_all(&fs::read(path)?)?;
                return Err(io::Error::other("server failed to start"));
            }
            if byte[0] == b'\n' {
                break;
            }
            line.push(byte[0]);
        }
        let address = String::from_utf8_lossy(&line);
        if !address.starts_with("Mission board: http://127.0.0.1:") {
            return Err(io::Error::other("server failed to start"));
        }
        self.hint = format!(
            "serve {} · {HINT}",
            address.trim_start_matches("Mission board: http://")
        );
        server.1 = false;
        self.server = Some(server);
        Ok(())
    }

    fn paint(&mut self, full: bool) -> io::Result<()> {
        Self::paint_to(&mut io::stdout().lock(), &self.frame, &mut self.spin, full)
    }

    fn paint_to(out: &mut impl Write, frame: &str, spin: &mut usize, full: bool) -> io::Result<()> {
        let glyph = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"][*spin];
        write!(out, "\x1b[H")?;
        if full {
            write!(out, "\x1b[2J\x1b[3J")?;
        }
        for line in frame.split('\n') {
            check()?;
            writeln!(out, "{}\x1b[K", line.replace('\x01', glyph))?;
        }
        *spin = (*spin + 1) % 10;
        if full {
            write!(out, "\x1b[J")?;
        }
        out.flush()
    }

    fn refresh(
        &mut self,
        b: &mut Board,
        c: &Config,
        columns: &str,
        delay: i32,
    ) -> io::Result<bool> {
        let path = format!("{}.frame", c.cache);
        let next = format!("{}.selection-next", c.cache);
        let file = fs::File::create(&path)?;
        let mut job = Job(
            b.snapshot(c)
                .env("BOARD_COLUMNS", columns)
                .env("BOARD_SELECTION_FILE", &next)
                .stdin(Stdio::null())
                .stdout(file)
                .spawn()?,
            false,
        );
        let mut changed = false;
        let status = loop {
            if let Some(status) = job.0.try_wait()? {
                break status;
            }
            changed |= b.key(c, delay)?;
            if self.animate {
                self.paint(false)?
            }
        };
        if changed {
            return Ok(false);
        }
        self.frame = if status.success() {
            if std::path::Path::new(&next).is_file() {
                fs::rename(next, format!("{}.selection", c.cache))?;
            }
            fs::read_to_string(path)?.trim_end_matches('\n').into()
        } else {
            "board: refresh failed (retrying)".into()
        };
        let hint = footer(&self.hint, columns, c.color)?;
        self.frame.push('\n');
        self.frame.push_str(&hint);
        self.paint(true)?;
        Ok(true)
    }

    fn watch(&mut self, mut b: Board, c: &Config) -> io::Result<()> {
        if let Some(port) = &b.port {
            self.serve(port, c)?
        }
        self.state = output(Command::new("stty").arg("-g").stdin(Stdio::inherit()))?;
        output(
            Command::new("stty")
                .args(["-icanon", "-echo", "min", "1", "time", "0"])
                .stdin(Stdio::inherit()),
        )?;
        let fps = fps();
        let delay = ((1000 + fps / 2) / fps) as i32;
        io::stdout().write_all(b"\x1b[?25l")?;
        let mut previous = String::new();
        loop {
            check()?;
            let size = output(Command::new("stty").arg("size").stdin(Stdio::inherit()))
                .unwrap_or_default();
            let (rows, cols) = size.split_once(' ').unwrap_or_default();
            let wide = cols.parse::<usize>().unwrap_or(0) > 1;
            let columns = if wide { cols } else { "" };
            self.animate &= previous == size;
            let fresh = self.refresh(&mut b, c, columns, delay)?;
            let height = rows.parse().unwrap_or(0usize);
            previous = size;
            if !fresh {
                continue;
            }
            self.animate = can_animate(&self.frame, c.color, height);
            if !self.animate {
                b.key(
                    c,
                    b.interval.saturating_mul(1000).min(i32::MAX as u64) as i32,
                )?;
            } else {
                for tick in (0..b.interval.saturating_mul(fps)).rev() {
                    if b.key(c, delay)? {
                        break;
                    }
                    if tick != 0 {
                        self.paint(false)?
                    }
                }
            }
        }
    }
}
impl Board {
    fn key(&mut self, c: &Config, delay: i32) -> io::Result<bool> {
        if !ready(0, delay)? {
            return Ok(false);
        }
        let mut key = [0; 3];
        // Avoid stdin read-ahead: poll must see each byte of an escape sequence.
        let mut input = fs::File::from(io::stdin().as_fd().try_clone_to_owned()?);
        input.read_exact(&mut key[..1])?;
        if key[0] == 27 {
            for part in &mut key[1..] {
                if !ready(0, 50)? {
                    break;
                }
                input.read_exact(std::slice::from_mut(part))?;
            }
        }
        match &key {
            [b'q', ..] => return Err(io::ErrorKind::ConnectionAborted.into()),
            [b'd', ..] => self.done = !self.done,
            [b'a', ..] => self.all = !self.all,
            [k @ (b'p' | b'c' | b'r' | b'A'), ..] => {
                let view = match k {
                    b'p' => "current-running",
                    b'c' => "current",
                    b'r' => "running",
                    _ => "projects",
                };
                let next = if self.view == view {
                    self.previous
                } else {
                    view
                };
                if next.is_empty() {
                    return Ok(false);
                }
                self.previous = self.view;
                self.view = next;
                self.cursor = 0;
            }
            [b'j' | b'k' | b' ' | b'\n' | b'\r', ..] | [27, b'[', b'A' | b'B'] => {
                return Ok(self.select(c, key))
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
pub(super) fn run(board: Board, c: &Config) -> io::Result<u8> {
    for sig in [libc::SIGHUP, libc::SIGTERM, libc::SIGINT] {
        // SAFETY: the handler only stores the first signal in a lock-free atomic.
        unsafe {
            libc::signal(sig, quit as *const () as libc::sighandler_t);
        }
    }
    let mut screen = Screen {
        state: String::new(),
        server: None,
        hint: HINT.into(),
        frame: String::new(),
        animate: false,
        spin: 0,
    };
    let result = screen.watch(board, c);
    let sig = SIGNAL.load(Ordering::Relaxed);
    drop(screen);
    finish(result, sig)
}

fn can_animate(frame: &str, color: bool, height: usize) -> bool {
    color && frame.contains('\x01') && frame.split('\n').count() < height
}

fn finish(result: io::Result<()>, sig: i32) -> io::Result<u8> {
    if sig != 0 {
        return Ok(128 + sig as u8);
    }
    match result {
        Err(e) if e.kind() == io::ErrorKind::ConnectionAborted => Ok(0),
        other => other.map(|_| 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_repaints_all_markers_without_clearing_scrollback() {
        let mut out = Vec::new();
        let mut spin = 9;
        let frame = "\x01 work\n\x01 more";
        Screen::paint_to(&mut out, frame, &mut spin, true).unwrap();
        assert_eq!(
            out,
            "\x1b[H\x1b[2J\x1b[3J⠏ work\x1b[K\n⠏ more\x1b[K\n\x1b[J".as_bytes()
        );
        out.clear();
        Screen::paint_to(&mut out, frame, &mut spin, false).unwrap();
        assert_eq!(out, "\x1b[H⠋ work\x1b[K\n⠋ more\x1b[K\n".as_bytes());
    }

    #[test]
    fn animation_needs_color_a_marker_and_space_below_the_footer() {
        let frame = "\x01 work\nhint\ncontinued";
        assert!(can_animate(frame, true, 4));
        assert!(!can_animate(frame, true, 3));
        assert!(!can_animate(frame, true, 2));
        assert!(!can_animate(frame, false, 4));
        assert!(!can_animate("idle", true, 4));
    }

    #[test]
    fn failed_row_write_preserves_spin_and_quit_signal_takes_priority() {
        let mut spin = 0;
        for sig in [0, libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            // Only the cursor-home escape fits.
            let mut buf = [0; 3];
            let result = Screen::paint_to(&mut &mut buf[..], "\x01 work", &mut spin, false);
            assert_eq!(buf, *b"\x1b[H");
            assert_eq!(spin, 0);
            if sig == 0 {
                assert_eq!(
                    finish(result, sig).unwrap_err().kind(),
                    io::ErrorKind::WriteZero
                );
            } else {
                assert_eq!(finish(result, sig).unwrap(), 128 + sig as u8);
            }
        }
        let mut out = Vec::new();
        Screen::paint_to(&mut out, "\x01 work", &mut spin, false).unwrap();
        assert_eq!(out, "\x1b[H⠋ work\x1b[K\n".as_bytes());
        assert_eq!(
            finish(Err(io::ErrorKind::Interrupted.into()), 0)
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
    }
}
