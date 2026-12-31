//! tiny_http does not expose accepted streams for setting idle timeouts.
//! A private Unix socket keeps HTTP parsing in tiny_http without exposing
//! a second TCP port. Only the loopback side needs deadlines.
use super::*;
use std::{
    net::Shutdown,
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn stop(_: i32) {
    STOP.store(true, Ordering::Relaxed);
}

fn relay(stream: TcpStream, path: &Path) -> io::Result<()> {
    let idle = Some(Duration::from_secs(10));
    stream.set_read_timeout(idle)?;
    stream.set_write_timeout(idle)?;
    // A silent connection needs no parser or forwarding threads.
    if stream.peek(&mut [0])? == 0 {
        return Ok(());
    }
    let backend = UnixStream::connect(path)?;
    backend.set_write_timeout(idle)?;
    thread::scope(|scope| {
        scope.spawn(|| {
            let _ = io::copy(&mut (&stream).take(65537 * 101), &mut &backend);
            let _ = backend.shutdown(Shutdown::Write);
        });
        let result = io::copy(&mut &backend, &mut &stream);
        let _ = stream.shutdown(Shutdown::Both);
        result.map(|_| ())
    })
}

pub(super) fn serve(
    socket: TcpListener,
    session: Option<&OsString>,
    app: Arc<Server>,
) -> io::Result<()> {
    for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // SAFETY: the handler only sets a lock-free flag. Return through Drop
        // so the private listener and its directory are removed on shutdown.
        unsafe {
            libc::signal(sig, stop as *const () as libc::sighandler_t);
        }
    }
    let addr = socket.local_addr()?;
    let dir = tempfile::Builder::new()
        .prefix("ta-board.")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")?;
    let path = dir.path().join("http");
    let http = tiny_http::Server::http_unix(&path).map_err(io::Error::other)?;
    let accept = thread::Builder::new().spawn(move || -> io::Result<()> {
        for stream in socket.incoming() {
            let stream = stream?;
            let path = path.clone();
            thread::Builder::new().spawn(move || relay(stream, &path))?;
        }
        Ok(())
    })?;
    println!("Mission board: http://{addr}");
    io::stdout().flush()?;
    let mut next_check = Instant::now();
    while !STOP.load(Ordering::Relaxed) {
        if accept.is_finished() {
            return accept.join().unwrap();
        }
        if let Some(name) = session.filter(|_| Instant::now() >= next_check) {
            if !ta_tmux::cmd::command()
                .args(["has-session", "-t"])
                .arg(name)
                .output()?
                .status
                .success()
            {
                break;
            }
            next_check = Instant::now() + Duration::from_secs(1);
        }
        if let Some(req) = http.recv_timeout(Duration::from_millis(100))? {
            let app = app.clone();
            thread::Builder::new().spawn(move || app.handle(req, addr.port()))?;
        }
    }
    Ok(())
}
