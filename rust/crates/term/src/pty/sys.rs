//! Pty, process, signal and tty system calls for the wrapper.

use libc::{c_int, c_void};
use rustix::{
    event::{fd_set_insert, fd_set_num_elements, FdSetElement, FdSetIter, Timespec},
    fs::{self, Mode, OFlags},
    io::{self as rio, Errno, FdFlags},
    process::{self, Pid, Signal, WaitOptions},
    pty::{self as rpty, OpenptFlags},
    termios::{
        self, ControlModes, InputModes, LocalModes, OptionalActions, OutputModes, SpecialCodeIndex,
        Termios,
    },
};
use std::{
    ffi::OsString,
    io, mem,
    os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd, RawFd},
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    ptr,
    sync::atomic::{AtomicI32, Ordering::Relaxed},
    time::Instant,
};

pub use rustix::termios::Winsize;

/// The relay passes descriptors as raw numbers: 0 and fds owned by a
/// [`Child`], [`Signals`] or the socket half (its listener too), all open
/// while it runs.
pub(crate) fn fd(raw: RawFd) -> BorrowedFd<'static> {
    // SAFETY: every caller passes a descriptor that stays open across the
    // call; none is kept past the relay that owns it.
    unsafe { BorrowedFd::borrow_raw(raw) }
}

pub(super) fn read(raw: RawFd, buf: &mut [u8]) -> io::Result<usize> {
    loop {
        match rio::read(fd(raw), &mut *buf) {
            Err(Errno::INTR) => continue,
            result => return result.map_err(io::Error::from),
        }
    }
}

pub(super) fn write(raw: RawFd, data: &[u8]) -> io::Result<usize> {
    rio::write(fd(raw), data).map_err(io::Error::from)
}

/// Readable descriptors, then writable ones.
pub type Ready = (Vec<RawFd>, Vec<RawFd>);

fn fd_set(fds: &[RawFd], nfds: RawFd) -> Vec<FdSetElement> {
    let mut set = vec![FdSetElement::default(); fd_set_num_elements(fds.len(), nfds)];
    for &fd in fds {
        fd_set_insert(&mut set, fd);
    }
    set
}

/// One `select(reads, writes, [])` call. Select, not poll: macOS poll does
/// not support ttys. rustix sizes the sets, so there is no `FD_SETSIZE` cap.
pub fn select(reads: &[RawFd], writes: &[RawFd], deadline: Option<Instant>) -> io::Result<Ready> {
    let nfds = reads.iter().chain(writes).max().map_or(0, |fd| fd + 1);
    let (mut r, mut w) = (fd_set(reads, nfds), fd_set(writes, nfds));
    let timeout = deadline.map(|deadline| {
        let left = deadline.saturating_duration_since(Instant::now());
        Timespec::try_from(left).unwrap_or(Timespec {
            tv_sec: i64::MAX,
            tv_nsec: 0,
        })
    });
    // SAFETY: callers pass only descriptors they keep open across the call.
    unsafe { rustix::event::select(nfds, Some(&mut r), Some(&mut w), None, timeout.as_ref()) }?;
    let (r, w): (Vec<RawFd>, Vec<RawFd>) =
        (FdSetIter::new(&r).collect(), FdSetIter::new(&w).collect());
    let ready = reads.iter().copied().filter(|fd| r.contains(fd)).collect();
    let writable = writes.iter().copied().filter(|fd| w.contains(fd)).collect();
    Ok((ready, writable))
}

fn cloexec(fd: impl AsFd) -> io::Result<()> {
    let flags = rio::fcntl_getfd(&fd)?;
    Ok(rio::fcntl_setfd(fd, flags | FdFlags::CLOEXEC)?)
}

pub(super) fn nonblocking(raw: RawFd) -> io::Result<()> {
    let flags = fs::fcntl_getfl(fd(raw))?;
    Ok(fs::fcntl_setfl(fd(raw), flags | OFlags::NONBLOCK)?)
}

pub fn isatty(raw: RawFd) -> bool {
    termios::isatty(fd(raw))
}

pub fn winsize(raw: RawFd) -> io::Result<Winsize> {
    Ok(termios::tcgetwinsize(fd(raw))?)
}

pub fn set_winsize(raw: RawFd, size: &Winsize) -> io::Result<()> {
    Ok(termios::tcsetwinsize(fd(raw), *size)?)
}

/// `os.killpg(pid, sig)`; an unknown signal number is `EINVAL`.
pub(super) fn killpg(pid: c_int, sig: c_int) -> io::Result<()> {
    let pid = Pid::from_raw(pid).ok_or(Errno::SRCH)?;
    let sig = Signal::from_named_raw(sig).ok_or(Errno::INVAL)?;
    Ok(process::kill_process_group(pid, sig)?)
}

static WAKE: AtomicI32 = AtomicI32::new(-1);
/// What `run` catches. All but SIGWINCH and SIGCHLD go to the child's group.
const CAUGHT: [c_int; 8] = [
    libc::SIGWINCH,
    libc::SIGINT,
    libc::SIGQUIT,
    libc::SIGHUP,
    libc::SIGTERM,
    libc::SIGUSR1,
    libc::SIGUSR2,
    libc::SIGCHLD,
];

extern "C" fn wake(sig: c_int) {
    let fd = WAKE.load(Relaxed);
    if fd >= 0 {
        let byte = sig as u8;
        // SAFETY: write is async-signal-safe and the byte outlives the call.
        unsafe { libc::write(fd, ptr::addr_of!(byte).cast::<c_void>(), 1) };
    }
}

/// `signal.set_wakeup_fd` plus no-op handlers. Dropping it stops the
/// wakeups; the handlers stay, as Python leaves them.
pub(super) struct Signals {
    pub(super) events: OwnedFd,
    _writer: OwnedFd,
}
impl Signals {
    pub(super) fn install() -> io::Result<Self> {
        let (events, writer) = rustix::pipe::pipe()?;
        cloexec(&events)?;
        cloexec(&writer)?;
        nonblocking(writer.as_raw_fd())?;
        WAKE.store(writer.as_raw_fd(), Relaxed);
        for sig in CAUGHT {
            // SAFETY: a zeroed sigaction with an empty mask is valid, and the
            // handler only writes one byte. rustix has no safe sigaction.
            unsafe {
                let mut action: libc::sigaction = mem::zeroed();
                action.sa_sigaction = wake as *const () as libc::sighandler_t;
                libc::sigemptyset(&mut action.sa_mask);
                if libc::sigaction(sig, &action, ptr::null_mut()) < 0 {
                    return Err(io::Error::last_os_error());
                }
            }
        }
        Ok(Self {
            events,
            _writer: writer,
        })
    }
}
impl Drop for Signals {
    fn drop(&mut self) {
        WAKE.store(-1, Relaxed);
    }
}

/// The forked child and the pty master.
pub struct Child {
    pub pid: c_int,
    pub master: OwnedFd,
}

/// `openpty()`: a master and its slave, both close-on-exec.
pub(super) fn openpty() -> io::Result<(OwnedFd, OwnedFd)> {
    let master = rpty::openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
    cloexec(&master)?;
    rpty::grantpt(&master)?;
    rpty::unlockpt(&master)?;
    let name = rpty::ptsname(&master, Vec::new())?;
    let flags = OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC;
    let slave = fs::open(name.as_c_str(), flags, Mode::empty())?;
    Ok((master, slave))
}

/// `pty.fork()` and the child's `execvp`, sized like the outer tty.
pub fn spawn(argv: &[OsString], name: &str, socket: &Path) -> io::Result<Child> {
    let initial = if isatty(0) { Some(winsize(0)?) } else { None };
    let (master, slave) = openpty()?;
    if let Some(size) = initial {
        set_winsize(slave.as_raw_fd(), &size)?;
    }
    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .env_remove("TMUX_PANE")
        .env("TMUX_AGENTS_NAME", name)
        .env("TMUX_AGENTS_SOCK", socket)
        .stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave));
    // SAFETY: the hook calls only async-signal-safe functions. Python's
    // child keeps the SIGPIPE and SIGXFSZ ignores its interpreter set.
    unsafe {
        command.pre_exec(|| {
            // login_tty(0): setsid, then the pty becomes the controlling terminal.
            process::setsid()?;
            process::ioctl_tiocsctty(rustix::stdio::stdin())?;
            libc::signal(libc::SIGPIPE, libc::SIG_IGN);
            libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
            Ok(())
        })
    };
    let pid = command.spawn()?.id() as c_int;
    Ok(Child { pid, master })
}

/// `waitpid(pid, 0)` when `block`, else `WNOHANG`: the raw status once
/// reaped, `None` while it still runs.
pub(super) fn wait(pid: c_int, block: bool) -> io::Result<Option<c_int>> {
    let pid = Pid::from_raw(pid).ok_or(Errno::CHILD)?;
    let flags = if block {
        WaitOptions::empty()
    } else {
        WaitOptions::NOHANG
    };
    loop {
        match process::waitpid(Some(pid), flags) {
            Err(Errno::INTR) => continue,
            Err(e) => return Err(e.into()),
            Ok(done) => return Ok(done.map(|(_, status)| status.as_raw())),
        }
    }
}

/// `os.waitstatus_to_exitcode`, with a signal `n` reported as `128 + n`.
pub fn exit_code(status: c_int) -> i32 {
    if libc::WIFSIGNALED(status) {
        128 + libc::WTERMSIG(status)
    } else {
        libc::WEXITSTATUS(status)
    }
}

/// `termios.tcgetattr(fd)` then `tty.setraw(fd)`; returns the saved mode.
pub fn setraw(raw: RawFd) -> io::Result<Termios> {
    let saved = termios::tcgetattr(fd(raw))?;
    let mut mode = saved.clone();
    mode.input_modes &= !(InputModes::IGNBRK
        | InputModes::BRKINT
        | InputModes::IGNPAR
        | InputModes::PARMRK
        | InputModes::INPCK
        | InputModes::ISTRIP
        | InputModes::INLCR
        | InputModes::IGNCR
        | InputModes::ICRNL
        | InputModes::IXON
        | InputModes::IXANY
        | InputModes::IXOFF);
    mode.output_modes &= !OutputModes::OPOST;
    mode.control_modes &= !(ControlModes::PARENB | ControlModes::CSIZE);
    mode.control_modes |= ControlModes::CS8;
    mode.local_modes &= !(LocalModes::ECHO
        | LocalModes::ECHOE
        | LocalModes::ECHOK
        | LocalModes::ECHONL
        | LocalModes::ICANON
        | LocalModes::IEXTEN
        | LocalModes::ISIG
        | LocalModes::NOFLSH
        | LocalModes::TOSTOP);
    mode.special_codes[SpecialCodeIndex::VMIN] = 1;
    mode.special_codes[SpecialCodeIndex::VTIME] = 0;
    termios::tcsetattr(fd(raw), OptionalActions::Flush, &mode)?;
    Ok(saved)
}

/// `restore_tty(saved)`.
pub fn restore_tty(saved: &Termios) -> io::Result<()> {
    Ok(termios::tcsetattr(fd(0), OptionalActions::Drain, saved)?)
}
