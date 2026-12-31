use crate::units::Outcome;
use std::{
    ffi::OsString,
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    os::fd::AsRawFd,
    process::{Command, ExitCode, Stdio},
    sync::{mpsc, Arc, Condvar, Mutex},
    thread,
    time::{Duration, Instant, SystemTime},
};
use ta_core::board::model::web_view;
use ta_core::json::{self, Style, Value};

pub use super::views::run;

mod request;
use request::{allowed, decode};

fn snapshot(flag: &str) -> Option<Value> {
    let mut cmd = crate::self_exe::self_exe("tmux-agents-board");
    cmd.arg("--json").args(Some(flag).filter(|s| !s.is_empty()));
    let body = output(cmd, Duration::from_secs(60))?;
    json::parse(&body).filter(|v| *v != Value::Null)
}

fn output(mut cmd: Command, timeout: Duration) -> Option<String> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = cmd.spawn().ok()?;
    let pipe = child.stdout.take()?;
    let (tx, rx) = mpsc::channel();
    let start = Instant::now();
    let read = move || tx.send(io::read_to_string(pipe));
    let _ = thread::Builder::new().spawn(read);
    let body = rx.recv_timeout(timeout).ok().and_then(Result::ok);
    while body.is_some() && start.elapsed() < timeout {
        match child.try_wait() {
            Ok(Some(status)) => return body.filter(|_| status.success()),
            Ok(None) => thread::park_timeout(Duration::from_millis(5)),
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}

#[derive(Default)]
struct Entry {
    value: Option<(Value, Instant, f64)>,
    busy: bool,
    generation: u64,
}
type Slot = Arc<(Mutex<Entry>, Condvar)>;
type Loader = Arc<dyn Fn(&str) -> Option<Value> + Send + Sync>;
struct Cache {
    slots: [Slot; 3],
    load: Loader,
    ttl: f64,
    wait: Duration,
    hard: Duration,
}

fn seconds(key: &str, default: f64) -> f64 {
    let raw = std::env::var(key).unwrap_or_default();
    raw.trim()
        .parse()
        .ok()
        .filter(|n| *n >= 0.)
        .unwrap_or(default)
}

impl Cache {
    fn kick(&self, i: usize) -> (Instant, Option<u64>) {
        let slot = &self.slots[i];
        let mut e = slot.0.lock().unwrap();
        let now = Instant::now();
        let ttl = if i == 1 { 20. * self.ttl } else { self.ttl };
        let recent = |t: Instant| now.duration_since(t).as_secs_f64() < ttl;
        if e.value.as_ref().is_some_and(|(_, t, _)| recent(*t)) {
            return (now, None);
        }
        if !e.busy {
            let (slot, load) = (slot.clone(), self.load.clone());
            e.busy = thread::Builder::new()
                .spawn(move || {
                    let value = load(["--projects", "", "--running"][i]);
                    let mut e = slot.0.lock().unwrap();
                    if let Some(v) = value {
                        let wall = SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default();
                        e.value = Some((v, Instant::now(), wall.as_secs_f64()));
                    }
                    e.busy = false;
                    e.generation += 1;
                    slot.1.notify_all();
                })
                .is_ok();
        }
        (now, e.busy.then_some(e.generation))
    }

    fn get(&self, count: usize) -> Option<(Vec<Value>, f64, bool)> {
        let flights: Vec<_> = (0..count).map(|i| self.kick(i)).collect();
        let start = Instant::now();
        let (mut values, mut taken, mut stale) = (Vec::new(), f64::INFINITY, false);
        for (i, (now, flight)) in flights.into_iter().enumerate() {
            let (lock, ready) = &*self.slots[i];
            let mut e = lock.lock().unwrap();
            let cached = e.value.is_some();
            if let Some(g) = flight.filter(|_| !(cached && i == 1 && self.ttl > 0.)) {
                let limit = if cached { self.wait } else { self.hard };
                let left = limit.saturating_sub(start.elapsed());
                let busy = |e: &mut Entry| e.generation == g;
                e = ready.wait_timeout_while(e, left, busy).unwrap().0;
            }
            let (value, time, wall) = e.value.as_ref()?;
            values.push(value.clone());
            if i != 1 {
                stale |= flight.is_some() && *time < now;
                taken = taken.min(*wall);
            }
        }
        Some((values, taken, stale))
    }
}

const TEXT: &str = "text/plain; charset=utf-8";
const HTML: &str = "text/html; charset=utf-8";
const BAD: &str = "400 Bad Request";
const JSON: &str = "application/json";
type Response = (&'static str, &'static str, String);
pub type Document = fn(&str, Option<&Value>) -> (u16, String);
struct Server {
    page: &'static str,
    doc: Document,
    cache: Cache,
}
impl Server {
    fn route(&self, target: &str) -> Response {
        let url = target.split('#').next().unwrap();
        let (path, q) = url.split_once('?').unwrap_or((url, ""));
        match path {
            "/" => ("200 OK", HTML, self.page.into()),
            "/doc" => {
                let data = self.cache.get(1);
                let (status, page) = (self.doc)(q, data.as_ref().map(|d| &d.0[0]));
                let code = if status == 200 {
                    "200 OK"
                } else {
                    "404 Not Found"
                };
                (code, HTML, page)
            }
            "/board.json" => self.board(q),
            _ => ("404 Not Found", TEXT, "Not found\n".into()),
        }
    }

    fn board(&self, q: &str) -> Response {
        let field = |key: &str, default: &str| {
            q.split('&')
                .map(|s| s.split_once('=').unwrap_or((s, "")))
                .find(|(k, _)| decode(k) == key)
                .map_or_else(|| default.to_owned(), |(_, v)| decode(v))
        };
        let view = field("view", "current");
        let name = field("project", "");
        if !["current", "running", "projects", "project"].contains(&view.as_str()) {
            return (BAD, JSON, r#"{"error":"invalid view"}"#.into());
        }
        if view == "project"
            && (name.is_empty() || name.chars().count() > 200 || name.chars().any(char::is_control))
        {
            return (BAD, JSON, r#"{"error":"invalid project"}"#.into());
        }
        let count = if view == "running" { 3 } else { 2 };
        let Some((values, taken, stale)) = self.cache.get(count) else {
            let error = r#"{"error":"board snapshot unavailable"}"#;
            return ("503 Service Unavailable", JSON, error.into());
        };
        let data = web_view(&view, &name, &values, taken, stale);
        let body = json::dumps(&data, Style::Default);
        ("200 OK", "application/json; charset=utf-8", body)
    }

    fn request(&self, s: &TcpStream) -> io::Result<Response> {
        let mut lines = BufReader::new(s.take(65537 * 101)).lines();
        let first = lines.next().unwrap_or(Ok(String::new()))?;
        let mut words = first.split_ascii_whitespace();
        let (method, target) = (words.next(), words.next().unwrap_or(""));
        let mut hosts = vec![];
        for line in lines {
            let line = line?;
            if line.is_empty() {
                break;
            }
            let (k, v) = line.split_once(':').unwrap_or(("", ""));
            if k.eq_ignore_ascii_case("host") {
                hosts.push(v.trim_start_matches([' ', '\t']).to_owned());
            }
        }
        if hosts.len() != 1 || !allowed(&hosts[0], s.local_addr()?.port()) {
            let denied = "Host is not allowed";
            return Ok(("403 Host is not allowed", HTML, denied.into()));
        }
        if method != Some("GET") {
            let reason = "Unsupported method";
            return Ok(("501 Not Implemented", HTML, reason.into()));
        }
        Ok(self.route(target))
    }

    fn handle(&self, mut s: TcpStream) -> io::Result<()> {
        s.set_read_timeout(Some(Duration::from_secs(10)))?;
        s.set_write_timeout(Some(Duration::from_secs(10)))?;
        let (code, kind, body) = self.request(&s)?;
        write!(
            s,
            "HTTP/1.0 {code}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
             Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\r\n{body}",
            body.len()
        )
    }
}

fn existing(port: u16, page: &str) -> io::Result<bool> {
    let timeout = Duration::from_secs(2);
    let mut s = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), timeout)?;
    s.set_read_timeout(Some(timeout))?;
    write!(s, "GET / HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\n\r\n")?;
    let reply = io::read_to_string(s.take((page.len() + 65536) as u64))?;
    Ok(reply
        .split_once("\r\n\r\n")
        .is_some_and(|(h, b)| h.split_whitespace().nth(1) == Some("200") && b == page))
}

fn listen(args: &[OsString], page: &'static str, doc: Document) -> io::Result<()> {
    let invalid = || io::Error::other("port must be between 0 and 65535");
    let options = super::parse(args).ok_or_else(invalid)?;
    let raw = options.get_one::<String>("PORT").ok_or_else(invalid)?;
    let port = raw.trim().parse().map_err(|_| invalid())?;
    if options.get_flag("ensure") && existing(port, page).unwrap_or(false) {
        return Ok(());
    }
    let socket = TcpListener::bind(("127.0.0.1", port))?;
    let cache = Cache {
        slots: Default::default(),
        load: Arc::new(snapshot),
        ttl: seconds("TMUX_AGENTS_BOARD_CACHE_SECS", 3.),
        wait: Duration::try_from_secs_f64(seconds("TMUX_AGENTS_BOARD_WAIT_SECS", 2.))
            .unwrap_or(Duration::MAX),
        hard: Duration::from_secs(30),
    };
    let server = Arc::new(Server { page, doc, cache });
    println!("Mission board: http://{}", socket.local_addr()?);
    io::stdout().flush()?;
    let session = options
        .get_many::<OsString>("session")
        .and_then(|mut sessions| sessions.next());
    loop {
        if let Some(name) = session {
            let mut check = ta_tmux::cmd::command();
            check.args(["has-session", "-t"]).arg(name);
            if !check.output()?.status.success() {
                return Ok(());
            }
            let mut fd = libc::pollfd {
                fd: socket.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one initialized descriptor, borrowed for this call.
            if unsafe { libc::poll(&mut fd, 1, 1000) } == 0 {
                continue;
            }
        }
        let (s, server) = (socket.accept()?.0, server.clone());
        thread::Builder::new().spawn(move || server.handle(s))?;
    }
}

pub fn serve(args: &[OsString], page: &'static str, doc: Document) -> Outcome {
    Some(match listen(args, page, doc) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tmux-agents board: {e}");
            ExitCode::FAILURE
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn server(load: Loader) -> Server {
        Server {
            page: "board",
            doc: |q, data| {
                if data.is_some() && q == "mission=M1" {
                    (200, "doc".into())
                } else {
                    (404, "unavailable".into())
                }
            },
            cache: Cache {
                slots: Default::default(),
                load,
                ttl: 0.,
                wait: Duration::from_millis(20),
                hard: Duration::from_secs(2),
            },
        }
    }

    fn fetch(server: &Server, target: &str, host: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
        let host = host.replace("PORT", &addr.port().to_string());
        write!(s, "{target} HTTP/1.1\r\n{host}\r\n\r\n").unwrap();
        thread::scope(|scope| {
            scope.spawn(|| server.handle(listener.accept().unwrap().0).unwrap());
            io::read_to_string(s).unwrap()
        })
    }
    const LOCAL: &str = "Host: localhost:PORT";
    fn data() -> Option<Value> {
        json::parse(r#"{"projects":[]}"#)
    }

    #[test]
    fn routes() {
        let app = server(Arc::new(|_| data()));
        let root = fetch(&app, "GET /", LOCAL);
        for header in [
            "HTTP/1.0 200 OK",
            "Content-Length: 5",
            "Content-Type: text/html; charset=utf-8",
            "Cache-Control: no-store",
            "X-Content-Type-Options: nosniff",
        ] {
            assert!(root.contains(header), "{root}");
        }
        assert!(root.ends_with("\r\n\r\nboard"));
        for (target, status) in [
            ("GET /doc?mission=M1", 200),
            ("GET /doc", 404),
            ("GET /board.json?view=running", 200),
            ("GET /board.json?view=project&project=%C2%80", 400),
            ("GET /board.json?view=", 400),
            ("GET /missing", 404),
            ("POST /", 501),
        ] {
            let reply = fetch(&app, target, "Host: Board.tail.ts.net:443");
            assert!(reply.starts_with(&format!("HTTP/1.0 {status} ")), "{reply}");
        }
        for host in [
            "",
            "Host: ts.net",
            "Host: a.ts.net.evil",
            "Host: localhost:PORT\r\nHost: localhost:PORT",
            "Host: -a.ts.net",
        ] {
            assert!(fetch(&app, "GET /", host).starts_with("HTTP/1.0 403"));
        }
        let failed = server(Arc::new(|_| None));
        assert!(fetch(&failed, "GET /board.json", LOCAL).starts_with("HTTP/1.0 503"));
    }

    #[test]
    fn project_names_never_reach_the_loader_or_the_filesystem() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        // Opening a FIFO with no writer blocks: a read of the name times out.
        let fifo = dir.path().join("trap");
        let c = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: c is a valid NUL-terminated path for this call.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        let flags = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&flags);
        let app = server(Arc::new(move |flag| {
            seen.lock().unwrap().push(flag.to_owned());
            data()
        }));
        let trap = fifo.to_str().unwrap().replace('/', "%2F");
        for name in [trap.as_str(), "..%2F..%2Fetc%2Fpasswd", "%2Fetc%2Fpasswd"] {
            let target = format!("GET /board.json?view=project&project={name}");
            let reply = fetch(&app, &target, LOCAL);
            assert!(reply.starts_with("HTTP/1.0 200 "), "{reply}");
        }
        let flags = flags.lock().unwrap();
        assert!(!flags.is_empty());
        assert!(
            flags
                .iter()
                .all(|f| ["--projects", ""].contains(&f.as_str())),
            "{flags:?}"
        );
    }

    #[test]
    fn slow_refresh_shares_flight_and_serves_stale() {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let (release, gate) = mpsc::channel();
        let gate = Mutex::new(gate);
        let app = server(Arc::new(move |flag| {
            if flag == "--projects" && count.fetch_add(1, Ordering::SeqCst) > 0 {
                gate.lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(3))
                    .ok()?;
                return None;
            }
            data()
        }));
        let get = || fetch(&app, "GET /board.json", LOCAL);
        assert!(get().contains(r#""stale": false"#));
        let slow = get();
        assert!(
            slow.starts_with("HTTP/1.0 200") && slow.contains(r#""stale": true"#),
            "{slow}"
        );
        assert!(get().contains(r#""stale": true"#));
        let (lock, ready) = &*app.cache.slots[0];
        let entry = lock.lock().unwrap();
        assert!(entry.busy);
        release.send(()).unwrap();
        let (entry, _) = ready
            .wait_timeout_while(entry, Duration::from_secs(2), |e| e.busy)
            .unwrap();
        assert_eq!(entry.generation, 2);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    fn gated(ttl: f64, load: Loader) -> Cache {
        let (wait, hard) = (Duration::from_secs(2), Duration::from_secs(3));
        let slots = Default::default();
        Cache {
            slots,
            load,
            ttl,
            wait,
            hard,
        }
    }

    fn settle(slot: &Slot) {
        let (lock, ready) = &**slot;
        let entry = lock.lock().unwrap();
        let idle = ready.wait_timeout_while(entry, Duration::from_secs(3), |e| e.busy);
        assert!(!idle.unwrap().0.busy);
    }

    #[test]
    fn five_waiters_share_one_flight() {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let (release, gate) = mpsc::channel();
        let gate = Mutex::new(gate);
        let mut cache = gated(
            60.,
            Arc::new(move |_| {
                count.fetch_add(1, Ordering::SeqCst);
                let gate = gate.lock().unwrap();
                gate.recv_timeout(Duration::from_secs(3)).ok()?;
                data()
            }),
        );
        // Without a good snapshot the hard limit ends the wait unavailable.
        cache.hard = Duration::from_millis(50);
        assert!(cache.get(1).is_none());
        cache.hard = Duration::from_secs(3);
        // Early callers wait on the open flight, late ones read its fresh value.
        let out: Vec<_> = thread::scope(|scope| {
            let waiters: Vec<_> = (0..5).map(|_| scope.spawn(|| cache.get(1))).collect();
            release.send(()).unwrap();
            waiters.into_iter().map(|w| w.join().unwrap()).collect()
        });
        assert!(out.iter().all(|o| o
            .as_ref()
            .is_some_and(|(v, _, stale)| v.len() == 1 && !stale)));
        assert!(cache.get(1).is_some_and(|(_, _, stale)| !stale));
        assert_eq!(calls.load(Ordering::SeqCst), 1, "fresh cache reran");
    }

    #[test]
    fn optional_start_snapshot_is_not_waited_on_and_never_stale() {
        let starts = Arc::new(AtomicUsize::new(0));
        let count = starts.clone();
        let (release, gate) = mpsc::channel();
        let gate = Mutex::new(gate);
        let cache = gated(
            1e-4,
            Arc::new(move |flag| {
                if flag.is_empty() && count.fetch_add(1, Ordering::SeqCst) > 0 {
                    let gate = gate.lock().unwrap();
                    gate.recv_timeout(Duration::from_secs(3)).ok()?;
                }
                data()
            }),
        );
        assert!(cache.get(2).is_some_and(|(_, _, stale)| !stale));
        // Past the start slot's 20x TTL, so its refresh starts and blocks.
        thread::sleep(Duration::from_millis(10));
        let begun = Instant::now();
        let (values, _, stale) = cache.get(2).unwrap();
        assert!(begun.elapsed() < Duration::from_millis(250));
        assert!(values.len() == 2 && !stale);
        assert!(cache.slots[1].0.lock().unwrap().busy);
        release.send(()).unwrap();
        settle(&cache.slots[1]);
        assert_eq!(starts.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn ensure_matches_only_same_page() {
        let app = server(Arc::new(|_| None));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::scope(|scope| {
            scope.spawn(|| {
                app.handle(listener.accept().unwrap().0).unwrap();
                app.handle(listener.accept().unwrap().0).unwrap();
            });
            assert!(existing(port, "board").unwrap());
            assert!(!existing(port, "unrelated").unwrap());
        });
    }

    #[test]
    fn child_timeout_and_failed_exit() {
        let stub = |script: &str| {
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", script]);
            cmd
        };
        assert_eq!(
            output(stub("printf ok"), Duration::from_secs(2)).as_deref(),
            Some("ok")
        );
        assert_eq!(
            output(stub("printf partial; exit 1"), Duration::from_secs(2)),
            None
        );
        assert_eq!(
            output(stub("kill -STOP $$"), Duration::from_millis(50)),
            None
        );
    }
}
