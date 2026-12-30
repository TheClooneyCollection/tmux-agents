//! Pty, process, signal and tty system calls for the wrapper.

use libc::{c_int, c_void, pid_t};
use std::{
    ffi::OsString,
    io, mem,
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    ptr,
    sync::atomic::{AtomicI32, Ordering::Relaxed},
};

pub(super) fn os(result: c_int) -> io::Result<c_int> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

pub(super) fn read(fd: RawFd, buf: &mut [u8]) -> io::Result<usize> {
    loop {
        // SAFETY: the buffer is valid for its length.
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast::<c_void>(), buf.len()) };
        match usize::try_from(n) {
            Ok(n) => return Ok(n),
            Err(_) => match io::Error::last_os_error() {
                e if e.kind() == io::ErrorKind::Interrupted => continue,
                e => return Err(e),
            },
        }
    }
}

fn set_flag(fd: RawFd, get: c_int, set: c_int, flag: c_int) -> io::Result<()> {
    // SAFETY: fcntl on a descriptor the caller owns.
    let flags = os(unsafe { libc::fcntl(fd, get) })?;
    // SAFETY: as above.
    os(unsafe { libc::fcntl(fd, set, flags | flag) }).map(drop)
}

fn cloexec(fd: RawFd) -> io::Result<()> {
    set_flag(fd, libc::F_GETFD, libc::F_SETFD, libc::FD_CLOEXEC)
}

pub(super) fn nonblocking(fd: RawFd) -> io::Result<()> {
    set_flag(fd, libc::F_GETFL, libc::F_SETFL, libc::O_NONBLOCK)
}

pub fn isatty(fd: RawFd) -> bool {
    // SAFETY: isatty only inspects the descriptor.
    unsafe { libc::isatty(fd) == 1 }
}

pub fn winsize(fd: RawFd) -> io::Result<libc::winsize> {
    // SAFETY: a zeroed winsize is valid; TIOCGWINSZ fills it.
    let mut size: libc::winsize = unsafe { mem::zeroed() };
    // SAFETY: as above.
    os(unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut size) })?;
    Ok(size)
}

pub fn set_winsize(fd: RawFd, size: &libc::winsize) -> io::Result<()> {
    // SAFETY: TIOCSWINSZ reads the borrowed winsize.
    os(unsafe { libc::ioctl(fd, libc::TIOCSWINSZ, size) }).map(drop)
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
        let mut fds = [0; 2];
        // SAFETY: pipe fills two descriptors that are then owned here.
        os(unsafe { libc::pipe(fds.as_mut_ptr()) })?;
        // SAFETY: as above.
        let (events, writer) =
            unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        cloexec(events.as_raw_fd())?;
        cloexec(writer.as_raw_fd())?;
        nonblocking(writer.as_raw_fd())?;
        WAKE.store(writer.as_raw_fd(), Relaxed);
        for sig in CAUGHT {
            // SAFETY: a zeroed sigaction with an empty mask is valid, and the
            // handler only writes one byte.
            unsafe {
                let mut action: libc::sigaction = mem::zeroed();
                action.sa_sigaction = wake as *const () as libc::sighandler_t;
                libc::sigemptyset(&mut action.sa_mask);
                os(libc::sigaction(sig, &action, ptr::null_mut()))?;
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
    pub pid: pid_t,
    pub master: OwnedFd,
}

/// `pty.fork()` and the child's `execvp`, sized like the outer tty.
pub fn spawn(argv: &[OsString], name: &str, socket: &Path) -> io::Result<Child> {
    let initial = if isatty(0) { Some(winsize(0)?) } else { None };
    let (mut master, mut slave) = (0, 0);
    let (path, mode, size) = (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    // SAFETY: openpty fills two descriptors that are then owned here.
    os(unsafe { libc::openpty(&mut master, &mut slave, path, mode, size) })?;
    // SAFETY: as above.
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    cloexec(master.as_raw_fd())?;
    cloexec(slave.as_raw_fd())?;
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
            // setsid, then the pty becomes the controlling terminal.
            os(libc::login_tty(0))?;
            libc::signal(libc::SIGPIPE, libc::SIG_IGN);
            libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
            Ok(())
        })
    };
    let pid = command.spawn()?.id() as pid_t;
    Ok(Child { pid, master })
}

pub(super) fn wait(pid: pid_t, flags: c_int) -> io::Result<Option<c_int>> {
    let mut status = 0;
    loop {
        // SAFETY: waitpid writes the status of our own child.
        match os(unsafe { libc::waitpid(pid, &mut status, flags) }) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
            Ok(done) => return Ok((done != 0).then_some(status)),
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
pub fn setraw(fd: RawFd) -> io::Result<libc::termios> {
    // SAFETY: a zeroed termios is valid; tcgetattr fills it.
    let mut saved: libc::termios = unsafe { mem::zeroed() };
    // SAFETY: as above.
    os(unsafe { libc::tcgetattr(fd, &mut saved) })?;
    let mut mode = saved;
    mode.c_iflag &= !(libc::IGNBRK | libc::BRKINT | libc::IGNPAR | libc::PARMRK)
        & !(libc::INPCK | libc::ISTRIP | libc::INLCR | libc::IGNCR | libc::ICRNL)
        & !(libc::IXON | libc::IXANY | libc::IXOFF);
    mode.c_oflag &= !libc::OPOST;
    mode.c_cflag &= !(libc::PARENB | libc::CSIZE);
    mode.c_cflag |= libc::CS8;
    mode.c_lflag &= !(libc::ECHO | libc::ECHOE | libc::ECHOK | libc::ECHONL | libc::ICANON)
        & !(libc::IEXTEN | libc::ISIG | libc::NOFLSH | libc::TOSTOP);
    mode.c_cc[libc::VMIN] = 1;
    mode.c_cc[libc::VTIME] = 0;
    // SAFETY: tcsetattr reads the borrowed mode.
    os(unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &mode) })?;
    Ok(saved)
}

/// `restore_tty(saved)`.
pub fn restore_tty(saved: &libc::termios) -> io::Result<()> {
    // SAFETY: tcsetattr reads the borrowed mode.
    os(unsafe { libc::tcsetattr(0, libc::TCSADRAIN, saved) }).map(drop)
}
