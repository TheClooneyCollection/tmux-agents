use super::*;
use std::os::unix::fs::OpenOptionsExt;
const DEFAULTS: &str = "#{?client_name,#{client_name},-}\t#{?@tmux_agents_list_mode,#{@tmux_agents_list_mode},-}\t#{prefix}";
const SELECT_ON_LOAD: &str = r#"load:transform:if [ -s "$TMUX_AGENTS_SELECT_FILE" ]; then read -r n < "$TMUX_AGENTS_SELECT_FILE"; printf 'pos(%s)+unbind(load)' "$n"; fi"#;
const START: &str = r#"start:reload('$self' --initial-list)+execute-silent(mkdir -m 700 "$TMUX_AGENTS_PREVIEW_DIR" && { '$self' --preview-loop >/dev/null 2>&1 & printf '%s\n' "$!" >"$TMUX_AGENTS_PREVIEW_DIR/loop"; })"#;
const PAUSE: &str = r#"f12:unbind(f11)+execute-silent(printf 1 > "$TMUX_AGENTS_PREVIEW_DIR/paused")+change-preview-window(right,55%,nofollow,~7)+unbind(f12)"#;
const FOCUS: &str = r#"focus:execute-silent([ ! -d "$TMUX_AGENTS_PREVIEW_DIR" ] || : > "$TMUX_AGENTS_PREVIEW_DIR/paused")+rebind(f11,f12)+change-preview-window(right,55%,follow,~7)+refresh-preview"#;
const FOLLOW: &str = r#"ctrl-f:execute-silent(: > "$TMUX_AGENTS_PREVIEW_DIR/paused")+rebind(f11,f12)+change-preview-window(right,55%,follow,~7)+preview-bottom+refresh-preview"#;
const FOOTER: &str = "--footer=enter open · ^o jump (prefix+L back) · ^x dismiss\n^d clean done · ^a all/sub · ^t this/all windows · ^r refresh · prefix+d close\npreview: wheel/shift-alt arrows scroll · ^f follow";
const PREVIEW: &str = r#"case {1} in command:*) '$self' --command-info {1} ;; closed:*) '$self' --closed-info {1} ;; *) '$self' --preview-info {1} ;; esac"#;

#[derive(Default)]

struct Picker<'a> {
    client: &'a str,
    select: &'a str,
    mode: &'a str,
    scope: &'a str,
}

pub(super) fn open(args: &[&str]) -> Result<()> {
    let mut opt = Picker::default();
    for pair in args.chunks(2) {
        let [key, v] = pair else {
            return Err(Error::Fail);
        };
        match *key {
            "--client" => opt.client = v,
            "--select" => opt.select = v,
            "--mode" => opt.mode = if v.is_empty() { "sub" } else { v },
            "--scope" => opt.scope = v,
            _ => {
                return Err(Error::Die(format!(
                    "unknown argument: {key} (try tmux-agents status; run tmux-agents --help)"
                )))
            }
        }
    }
    let defaults = tm(&["display-message", "-p", DEFAULTS])
        .map_err(|_| Error::Die("can't reach the tmux server".into()))?;
    let mut fields = defaults.split('\t');
    let client = fields.next().unwrap_or("");
    if opt.client.is_empty() && client != "-" {
        opt.client = client
    }
    let mode = fields.next().unwrap_or("");
    if opt.mode.is_empty() {
        opt.mode = mode
    }
    let output = choose(&opt, fields.next().unwrap_or(""))?;
    let mut lines = output.lines();
    let key = lines.next().unwrap_or("");
    let view = View::parse(lines.next().unwrap_or(""));
    if let Some(pane) = lines.next().and_then(|s| s.split_ascii_whitespace().next()) {
        actions::accept(opt.client, key, pane, view)?;
    }
    Ok(())
}

struct Files {
    dir: PathBuf,
    select: Option<PathBuf>,
}

impl Drop for Files {
    fn drop(&mut self) {
        if let Ok(s) = fs::read_to_string(self.dir.join("loop")) {
            if let Ok(pid) = s.trim().parse::<i32>() {
                if pid > 1 {
                    // SAFETY: only signal the positive child PID recorded by the start binding.
                    unsafe {
                        libc::kill(pid, libc::SIGTERM);
                    }
                }
            }
        }
        let _ = fs::remove_dir_all(&self.dir);
        if let Some(p) = &self.select {
            let _ = fs::remove_file(p);
        }
    }
}

fn choose(opt: &Picker, prefix: &str) -> Result<String> {
    let tmp = env::temp_dir();
    let id = ta_core::ids::new_message_id().map_err(|_| Error::Fail)?;
    let mut files = Files {
        dir: tmp.join(format!("tmux-agents-preview-{}-{id}", std::process::id())),
        select: None,
    };
    let mut cmd = Command::new("fzf");
    let view = View {
        all: opt.mode == "all",
        windows: opt.scope == "all",
    };
    cmd.env("TMUX_AGENTS_LIST_CLIENT", opt.client)
        .env("TMUX_AGENTS_LIST_FIELDS", "1")
        .env("TMUX_AGENTS_PREVIEW_DIR", &files.dir)
        .args([
            "--read0",
            "--ansi",
            "--reverse",
            "--no-sort",
            "--no-hscroll",
            "--header-lines=1",
            "--delimiter=\x1f",
            "--with-nth=3..",
            "--nth=2,4",
        ])
        .arg(format!("--prompt={}", view.prompt()));
    if !opt.select.is_empty() {
        let p = tmp.join(format!("tmux-agents-select.{id}"));
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&p)
            .map_err(|_| Error::Fail)?;
        cmd.env("TMUX_AGENTS_SELECT", opt.select)
            .env("TMUX_AGENTS_SELECT_FILE", &p);
        files.select = Some(p);
        cmd.args(["--bind", SELECT_ON_LOAD]);
    }
    bindings(&mut cmd, prefix);
    match cmd.stdin(Stdio::null()).stderr(Stdio::inherit()).output() {
        Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => missing(),
        _ => Ok(String::new()),
    }
}

fn missing() -> Result<String> {
    use std::io::IsTerminal;
    eprintln!(
        "tmux-agents: fzf is required for the agent list (prefix + a).
Install it with: brew install fzf  (macOS)
             or: apt install fzf   (Debian/Ubuntu)
Other tmux-agents commands still work without fzf."
    );
    if io::stdin().is_terminal() && io::stderr().is_terminal() {
        eprintln!("\nPress any key to close.");
        read_key();
    }
    Err(Error::Fail)
}

/// `IFS= read -r -s -n 1 </dev/tty`: one key, not echoed.
fn read_key() {
    use std::io::Read;
    use std::os::unix::io::AsRawFd;
    let Ok(mut tty) = fs::File::open("/dev/tty") else {
        return;
    };
    let fd = tty.as_raw_fd();
    // SAFETY: a zeroed termios is valid; tcgetattr fills it.
    let mut saved: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: fd is open for the call and saved is writable.
    let got = unsafe { libc::tcgetattr(fd, &mut saved) } == 0;
    let mut raw = saved;
    raw.c_lflag &= !(libc::ICANON | libc::ECHO);
    raw.c_cc[libc::VMIN] = 1;
    raw.c_cc[libc::VTIME] = 0;
    // SAFETY: fd is open and raw is a valid mode.
    let set = got && unsafe { libc::tcsetattr(fd, libc::TCSANOW, &raw) } == 0;
    let _ = tty.read(&mut [0u8; 1]);
    if set {
        // SAFETY: as above; saved is the mode read before.
        unsafe { libc::tcsetattr(fd, libc::TCSANOW, &saved) };
    }
}

fn bindings(cmd: &mut Command, prefix: &str) {
    let dir = here();
    let exe = format!("{dir}/tmux-agents");
    if let [b'C', b'-', k @ b'a'..=b'z'] = prefix.as_bytes() {
        cmd.arg("--bind")
            .arg(format!(
                "ctrl-{}:execute-silent(tmux set-option -g @tmux_agents_prefix_at $(date +%s))",
                *k as char
            ))
            .arg("--bind")
            .arg(format!("d:transform:'{exe}' --prefix-d"));
    }
    cmd.args(["--with-shell", "bash -c", "--listen"]);
    cmd.arg("--bind").arg(START.replace("$self", &exe));
    cmd.arg("--bind").arg(r#"f11:refresh-preview"#);
    cmd.arg("--bind").arg(PAUSE);
    cmd.arg("--bind").arg(FOCUS);
    cmd.arg("--bind")
        .arg(r#"shift-up:trigger(f12)+preview-up,shift-down:trigger(f12)+preview-down"#);
    cmd.arg("--bind").arg(
        r#"alt-up:trigger(f12)+preview-half-page-up,alt-down:trigger(f12)+preview-half-page-down"#,
    );
    cmd.arg("--bind").arg(r#"preview-scroll-up:trigger(f12)+preview-up,preview-scroll-down:trigger(f12)+preview-down"#);
    cmd.arg("--bind").arg(
        r#"shift-scroll-up:trigger(f12)+preview-up,shift-scroll-down:trigger(f12)+preview-down"#,
    );
    cmd.arg("--bind").arg(FOLLOW);
    cmd.args([FOOTER, "--footer-border=rounded"]);
    cmd.arg("--preview").arg(PREVIEW.replace("$self", &exe));
    cmd.arg("--preview-window=right,55%,follow,~7");
    cmd.arg("--bind").arg(
        r#"ctrl-x:execute-silent('$self' --dismiss {1})+reload('$self' --list)"#
            .replace("$self", &exe),
    );
    cmd.arg("--bind")
        .arg(r#"ctrl-r:reload('$self' --list)"#.replace("$self", &exe));
    cmd.arg("--bind").arg(
        r#"ctrl-d:execute('$here/tmux-dismiss' --done)+reload('$self' --list)"#
            .replace("$self", &exe)
            .replace("$here", &dir),
    );
    cmd.arg("--bind")
        .arg(r#"enter:transform:printf 'print(enter)+print(%s)+accept' "$FZF_PROMPT""#);
    cmd.arg("--bind")
        .arg(r#"ctrl-o:transform:printf 'print(ctrl-o)+print(%s)+accept' "$FZF_PROMPT""#);
    cmd.arg("--bind")
        .arg(r#"ctrl-t:transform:'$self' --toggle-scope "$FZF_PROMPT""#.replace("$self", &exe));
    cmd.arg("--bind")
        .arg(r#"ctrl-a:transform:'$self' --toggle "$FZF_PROMPT""#.replace("$self", &exe));
}
