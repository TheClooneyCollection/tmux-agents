//! An `openpty` harness around the wrapper. The wrapper and its stub child
//! are this test binary re-run on `entry` and `stub`, which do nothing in
//! an ordinary test run.

use super::relay::select;
use super::sys::{self, read, set_winsize, Signals};
use super::*;
use std::{
    env,
    ffi::OsString,
    fs, io, mem,
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    os::unix::fs::{FileTypeExt, PermissionsExt},
    path::PathBuf,
    process::{self, Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};
use ta_store::registry::{self as reg, Records};

#[test]
fn invalid_paths_and_registry_data_have_final_errors() {
    use std::os::unix::ffi::OsStringExt;
    let result = run(&[OsString::from_vec(vec![255])], None, |_, _| ());
    assert_eq!(result.unwrap_err().to_string(), "expected a UTF-8 path");
    assert_eq!(
        Error::from(reg::Error::Decline).to_string(),
        "invalid registry data"
    );
}

const ARGV: &str = "TA_PTY_ARGV";
const STUB: &str = "TA_PTY_STUB";

/// The wrapper: `run` with the argv in `TA_PTY_ARGV`.
#[test]
fn entry() {
    let Some(argv) = env::var(ARGV).ok() else {
        return;
    };
    let argv: Vec<OsString> = argv.split('\x1f').map(OsString::from).collect();
    let code = match run(&argv, None, |_, _| ()) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("tmux-agents run: {e}");
            1
        }
    };
    process::exit(code);
}

/// The stub agent: raw tty, echo, columns on SIGWINCH, 23 on SIGTERM.
#[test]
fn stub() {
    if env::var_os(STUB).is_none() {
        return;
    }
    setraw(0).unwrap();
    let signals = Signals::install().unwrap();
    let events = signals.events.as_raw_fd();
    let name = env::var("TMUX_AGENTS_NAME").unwrap();
    let sock = env::var("TMUX_AGENTS_SOCK").unwrap();
    write(1, format!("READY {name} {sock} END\n").as_bytes());
    let mut buf = [0; 4096];
    loop {
        let (ready, _) = select(&[events, 0], &[], None).unwrap();
        if ready.contains(&events) {
            let n = read(events, &mut buf).unwrap();
            for &sig in &buf[..n] {
                match libc::c_int::from(sig) {
                    libc::SIGTERM => process::exit(23),
                    libc::SIGWINCH => {
                        let cols = winsize(0).unwrap().ws_col;
                        write(1, format!("cols={cols}\n").as_bytes());
                    }
                    _ => {}
                }
            }
        }
        if ready.contains(&0) {
            match read(0, &mut buf) {
                Ok(n) if n > 0 => write(1, &buf[..n]),
                _ => process::exit(0),
            }
        }
    }
}

fn write(fd: RawFd, data: &[u8]) {
    // SAFETY: the buffer is valid for its length.
    let n = unsafe { libc::write(fd, data.as_ptr().cast(), data.len()) };
    assert_eq!(usize::try_from(n).ok(), Some(data.len()));
}

fn self_argv(test: &str) -> Vec<String> {
    let exe = env::current_exe().unwrap().to_str().unwrap().to_owned();
    let flags = [
        "--exact",
        test,
        "--nocapture",
        "--test-threads=1",
        "--quiet",
    ];
    [exe].into_iter().chain(flags.map(String::from)).collect()
}

fn stub_argv() -> Vec<String> {
    self_argv("pty::tests::stub")
}

fn temp() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = env::temp_dir().join(format!("ta-pty-{}-{n}", process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn registry(state: &Path) -> PathBuf {
    state.join("tmux-agents/direct/registry")
}

fn openpty() -> (OwnedFd, OwnedFd) {
    let (mut master, mut slave) = (0, 0);
    let (path, mode, size) = (ptr(), ptr(), ptr());
    // SAFETY: openpty fills two descriptors that are then owned here.
    assert_eq!(
        unsafe { libc::openpty(&mut master, &mut slave, path, mode, size) },
        0
    );
    // SAFETY: as above.
    unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) }
}

fn ptr<T>() -> *mut T {
    std::ptr::null_mut()
}

fn modes(fd: RawFd) -> [libc::tcflag_t; 4] {
    // SAFETY: a zeroed termios is valid; tcgetattr fills it.
    let mut t: libc::termios = unsafe { mem::zeroed() };
    // SAFETY: as above.
    assert_eq!(unsafe { libc::tcgetattr(fd, &mut t) }, 0);
    // Turning ICANON back on sets PENDIN on macOS.
    let lflag = t.c_lflag & !libc::PENDIN;
    [t.c_iflag, t.c_oflag, t.c_cflag, lflag]
}

fn wrapper(state: &Path, name: &str, argv: &[String], stdio: [Stdio; 3]) -> Command {
    let [stdin, stdout, stderr] = stdio;
    let mut command = Command::new(env::current_exe().unwrap());
    command
        .args(&self_argv("pty::tests::entry")[1..])
        .env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .env_remove("TMUX_AGENTS_SOCK")
        .env_remove("TMUX_AGENTS_MCP_PEERS")
        .env("TMUX_AGENTS_NAME", name)
        .env("XDG_STATE_HOME", state)
        .env(ARGV, argv.join("\x1f"))
        .env(STUB, "1")
        .stdin(stdin)
        .stdout(stdout)
        .stderr(stderr);
    command
}

/// A wrapper on the slave of a fresh pty.
struct Tty {
    child: process::Child,
    master: OwnedFd,
    slave: OwnedFd,
    cooked: [libc::tcflag_t; 4],
    seen: Vec<u8>,
    /// The wrapper's stderr; EOF means it exited.
    exited: io::PipeReader,
}

impl Tty {
    fn start(state: &Path, name: &str, argv: &[String]) -> Self {
        let (master, slave) = openpty();
        let cooked = modes(slave.as_raw_fd());
        let io = || Stdio::from(slave.try_clone().unwrap());
        let (exited, stderr) = io::pipe().unwrap();
        let stdio = [io(), io(), Stdio::from(stderr)];
        let child = wrapper(state, name, argv, stdio).spawn().unwrap();
        let seen = Vec::new();
        Tty {
            child,
            master,
            slave,
            cooked,
            seen,
            exited,
        }
    }

    /// Read until `token`; returns everything up to and including it.
    fn until(&mut self, token: &[u8]) -> Vec<u8> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let fd = self.master.as_raw_fd();
        while !self.seen.windows(token.len()).any(|w| w == token) {
            let (ready, _) = select(&[fd], &[], Some(deadline)).unwrap();
            let got = String::from_utf8_lossy(&self.seen);
            assert!(
                !ready.is_empty(),
                "timeout waiting for {token:?}, got {got:?}"
            );
            let mut buf = [0; 8192];
            let n = read(fd, &mut buf).unwrap();
            assert!(n > 0, "EOF waiting for {token:?}, got {got:?}");
            self.seen.extend_from_slice(&buf[..n]);
        }
        let at = self.seen.windows(token.len()).position(|w| w == token);
        self.seen.drain(..at.unwrap() + token.len()).collect()
    }

    /// The socket the stub printed.
    fn ready(&mut self, name: &str) -> PathBuf {
        let line = self.until(b" END\n");
        let line = String::from_utf8_lossy(&line);
        let rest = line.rsplit(&format!("READY {name} ")).next().unwrap();
        PathBuf::from(rest.trim_end_matches(" END\n"))
    }

    fn signal(&self, sig: libc::c_int) {
        // SAFETY: kill only sends a signal.
        assert_eq!(
            unsafe { libc::kill(self.child.id() as libc::pid_t, sig) },
            0
        );
    }

    /// Keep reading the master, so a TCSAFLUSH never waits on us, until
    /// the wrapper's stderr closes. Then reap it.
    fn exit(&mut self) -> process::ExitStatus {
        let fds = [self.master.as_raw_fd(), self.exited.as_raw_fd()];
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut buf = [0; 8192];
        loop {
            let (ready, _) = select(&fds, &[], Some(deadline)).unwrap();
            assert!(!ready.is_empty(), "wrapper did not exit");
            if ready.contains(&fds[0]) {
                let n = read(fds[0], &mut buf).unwrap();
                self.seen.extend_from_slice(&buf[..n]);
            }
            if ready.contains(&fds[1]) && read(fds[1], &mut buf).unwrap() == 0 {
                return self.child.wait().unwrap();
            }
        }
    }

    fn finish(mut self) -> i32 {
        let status = self.exit();
        let restored = modes(self.slave.as_raw_fd());
        assert_eq!(restored, self.cooked, "tty not restored");
        status.code().unwrap()
    }
}

fn is_socket(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.file_type().is_socket())
}

fn record(state: &Path, sock: &Path) -> reg::Map {
    let id = sock.file_stem().unwrap().to_str().unwrap();
    reg::read_record(&registry(state).join(format!("{id}.json"))).unwrap()
}

fn alive(record: &reg::Map) -> bool {
    get(record, "alive").is_some_and(reg::truthy)
}

#[test]
fn relays_io_signals_and_resize_then_unregisters() {
    let state = temp();
    let mut tty = Tty::start(&state, "receiver", &stub_argv());
    let sock = tty.ready("receiver");
    assert!(is_socket(&sock));
    let mode = sock
        .parent()
        .unwrap()
        .metadata()
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
    let live = record(&state, &sock);
    let pid = Value::Number(tty.child.id().to_string());
    assert!(alive(&live) && reg::py_eq(get(&live, "pid").unwrap(), &pid));
    assert_eq!(field(&live, "address"), format!("unix:{}", sock.display()));
    let size = libc::winsize {
        ws_row: 24,
        ws_col: 101,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    set_winsize(tty.slave.as_raw_fd(), &size).unwrap();
    tty.signal(libc::SIGWINCH);
    tty.until(b"cols=101\n");
    write(tty.master.as_raw_fd(), b"typed-bytes");
    tty.until(b"typed-bytes");
    tty.signal(libc::SIGTERM);
    assert_eq!(tty.finish(), 23);
    assert!(!sock.exists());
    let offline = record(&state, &sock);
    assert!(!alive(&offline));
    assert_eq!(get(&offline, "pid"), Some(&Value::Null));
}

#[test]
fn exit_codes_restore_the_tty_on_every_path() {
    let sh = |code: &str| vec!["/bin/sh".to_owned(), "-c".to_owned(), code.to_owned()];
    for (argv, code) in [
        (sh("exit 17"), 17),
        (sh("kill -9 $$"), 128 + libc::SIGKILL),
        (sh("kill -TERM $$"), 128 + libc::SIGTERM),
        (vec!["/nonexistent/agent".to_owned()], 127),
    ] {
        let state = temp();
        let mut tty = Tty::start(&state, "exits", &argv);
        if code == 127 {
            tty.until(b"[Errno 2] No such file or directory: '/nonexistent/agent'\r\n");
        }
        assert_eq!(tty.finish(), code, "{argv:?}");
        let records = fs::read_dir(registry(&state)).unwrap().flatten();
        let json = records.filter(|e| e.path().extension().is_some_and(|x| x == "json"));
        for entry in json {
            assert!(
                !alive(&reg::read_record(&entry.path()).unwrap()),
                "{argv:?}"
            );
        }
    }
}

#[test]
fn without_a_tty_the_child_gets_24_by_80() {
    let state = temp();
    let argv = ["/bin/sh", "-c", "stty size; exit 5"].map(String::from);
    let stdio = [Stdio::null(), Stdio::piped(), Stdio::null()];
    let mut command = wrapper(&state, "plain", &argv, stdio);
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(5));
    let out = String::from_utf8_lossy(&output.stdout);
    assert!(out.ends_with("24 80\r\n"), "{out:?}");
}

#[test]
fn stale_registration_recovers_after_the_wrapper_is_killed() {
    let state = temp();
    let mut tty = Tty::start(&state, "recover", &stub_argv());
    let sock = tty.ready("recover");
    tty.signal(libc::SIGKILL);
    tty.exit();
    assert!(is_socket(&sock) && alive(&record(&state, &sock)));
    let registry = registry(&state);
    {
        let _guard = ta_store::lock::locked(&registry.join(".lock"), true).unwrap();
        let live = reg::registrations(&registry, &Records::new(), &Probe::system()).unwrap();
        assert!(live.iter().all(|r| field(r, "name") != "recover"));
    }
    assert!(!sock.exists());
    assert!(!alive(&record(&state, &sock)));
    let mut again = Tty::start(&state, "recover", &stub_argv());
    assert_eq!(again.ready("recover"), sock);
    again.signal(libc::SIGTERM);
    assert_eq!(again.finish(), 23);
}

#[test]
fn register_refuses_live_names_and_reuses_offline_ids() {
    let registry = registry(&temp());
    let first = register(&registry, None, "dup", &[], "stub").unwrap();
    let id = field(&first.record, "agent_id").to_owned();
    let refused = |r: Result<Registration>| r.err().map(|e| e.to_string());
    let again = register(&registry, None, "dup", &[], "stub");
    assert_eq!(refused(again).as_deref(), Some("name already live"));
    let missing = register(&registry, None, "other", &["nobody"], "stub");
    let message = "missing or ambiguous configured peer: nobody";
    assert_eq!(refused(missing).as_deref(), Some(message));
    let other = register(&registry, None, "other", &["dup"], "stub").unwrap();
    let peers = Value::Array(vec![Value::String(id.clone())]);
    assert_eq!(get(&other.record, "peers"), Some(&peers));
    assert_eq!(field(&other.record, "kind"), "stub");
    unregister(&registry, &first).unwrap();
    assert!(!first.socket.exists() && is_socket(&other.socket));
    let reused = register(&registry, None, "dup", &[], "stub").unwrap();
    assert_eq!(field(&reused.record, "agent_id"), id);
    unregister(&registry, &reused).unwrap();
    unregister(&registry, &other).unwrap();
}

#[test]
fn agent_names_follow_the_basename_and_pattern() {
    let ok = |env: Option<&str>, argv0: &str| agent_name(env, argv0).ok();
    let pair = |kind: &str, name: &str| Some((kind.to_owned(), name.to_owned()));
    assert_eq!(ok(None, "/usr/bin/claude"), pair("claude", "claude"));
    assert_eq!(ok(Some(""), "codex/"), pair("codex", "codex"));
    assert_eq!(ok(Some("w-1.x~"), "/bin/sh"), pair("sh", "w-1.x~"));
    assert_eq!(ok(None, ".."), pair("..", ".."));
    assert_eq!(ok(None, "/"), None);
    assert_eq!(ok(Some("bad name"), "sh"), None);
    assert_eq!(ok(None, "a_b"), pair("a_b", "a_b"));
    assert_eq!(ok(None, "a+b"), None);
}

#[test]
fn exit_status_maps_signals_above_128() {
    assert_eq!(sys::exit_code(17 << 8), 17);
    assert_eq!(sys::exit_code(libc::SIGKILL), 128 + libc::SIGKILL);
}
