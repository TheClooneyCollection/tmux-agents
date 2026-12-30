use crate::{fallback::bin_dir, units::Outcome};
use std::{
    env,
    ffi::OsString,
    fs,
    path::Path,
    process::{Command, ExitCode},
};
use ta_core::ids::valid_message_id;
use ta_store::mailbox::META;
use ta_tmux::deliver::{self as pane, lib, ok, text, Settings};

const SCAN: &str = r#"find "$(dirname "$1")" "${2%/*/*}"/*/mailbox/*/new -type f \( -name '*.msg' -o -name '*.sending' -o -name '*.undelivered' \) 2>/dev/null | sort -t/ -k1 || true"#;

fn status(cmd: &mut Command) -> ExitCode {
    ExitCode::from(cmd.status().ok().and_then(|s| s.code()).unwrap_or(1) as u8)
}

pub fn run(args: &[OsString]) -> Outcome {
    let bin = bin_dir();
    let mode = args.first()?.to_str()?;
    if env::var("TMUX_ASK_IDENTITY_LOCKED").as_deref() != Ok("1") {
        let mut init = lib(
            &bin,
            r#"ensure_agent_ids; migrate_turn_state
        if [ "$1" = --retry-locked ]; then
            agent_identity_lock shared env TMUX_ASK_IDENTITY_LOCKED=1 "$here/tmux-ask" "$@"
        fi"#,
        );
        let code = status(init.args(args));
        if code != ExitCode::SUCCESS || mode == "--retry-locked" {
            return Some(code);
        }
    }
    let Some(cfg) = pane::settings(&bin) else {
        return Some(ExitCode::FAILURE);
    };
    if mode == "--retry-locked" {
        return Some(retry(&cfg, &args[1..]));
    }
    import(&cfg);
    if mode == "--pending" {
        pending(&cfg);
        return Some(ExitCode::SUCCESS);
    }
    Some(status(lib(&bin,r#"require_tmux; with_lock "$1/.retry.lock" --blocking "$here/tmux-ask" --retry-locked "${@:2}""#).arg(&cfg.queue).args(&args[1..])))
}

fn import(cfg: &Settings) {
    // The import helper accepts a callback. Collect the pane and full path
    // so the same delivery launcher handles migrated and retried messages.
    let script = r#"restart() { printf '%s\t%s\n' "$1" "$2"; }; mailbox_import "$1" "$2" restart"#;
    let mut cmd = lib(&bin_dir(), script);
    for line in text(cmd.args([&cfg.queue, &cfg.root])).lines() {
        if let Some((peer, path)) = line.split_once('\t') {
            if !pane::start(&bin_dir(), peer, Path::new(path)) {
                eprintln!("notice retained at {path}");
            }
        }
    }
}

type Info = std::collections::HashMap<&'static str, String>;

fn info(path: &str) -> Info {
    let mut m: Info = META.into_iter().map(|k| (k, String::new())).collect();
    let meta = Path::new(path.strip_suffix(".sending").unwrap_or(path)).with_extension("meta");
    let meta = if path.ends_with(".msg.sending") {
        meta
    } else {
        Path::new(path).with_extension("meta")
    };
    let data = fs::read_to_string(meta).unwrap_or_default();
    for line in data.split_inclusive('\n') {
        if let Some((key, value)) = line.strip_suffix('\n').and_then(|l| l.split_once('=')) {
            if let Some(field) = m.get_mut(key) {
                *field = value.to_owned()
            }
        }
    }
    if m["queued_at"].is_empty() {
        let name = path.rsplit('/').next().unwrap();
        m.insert("queued_at", name.split('-').next().unwrap().into());
    }
    if ["from_name", "to_name", "kind"]
        .iter()
        .any(|k| m[*k].is_empty())
    {
        let body = fs::read_to_string(path).unwrap_or_default();
        header(&mut m, body.lines().next().unwrap_or_default());
    }
    m
}

fn header(m: &mut Info, line: &str) {
    let Some(h) = line.strip_prefix('[') else {
        return;
    };
    if let Some((kind, _)) = h.split_once(" from ") {
        if m["kind"].is_empty() && !kind.contains(' ') {
            m.insert("kind", kind.into());
        }
    }
    let Some((names, end)) = h.rsplit_once(" via tmux-ask") else {
        return;
    };
    if !end.contains(']') {
        return;
    }
    if let Some((left, to)) = names.rsplit_once(" to ") {
        if m["to_name"].is_empty() && !to.contains(' ') {
            m.insert("to_name", to.into());
        }
        if let Some((_, from)) = left.rsplit_once(" from ") {
            if m["from_name"].is_empty() && !from.contains(' ') {
                m.insert("from_name", from.into());
            }
        }
    }
}

fn name(s: &str) -> &str {
    if s.is_empty() {
        "unknown"
    } else {
        s
    }
}

fn files(cfg: &Settings, script: &str) -> Vec<String> {
    text(lib(&bin_dir(), script).args([&cfg.queue, &cfg.root]))
        .lines()
        .map(String::from)
        .collect()
}

fn pending(cfg: &Settings) {
    println!("time\tsender\treceiver\tstate\tpath");
    for path in files(cfg, SCAN) {
        if !Path::new(&path).is_file() {
            continue;
        }
        let m = info(&path);
        println!(
            "{}\t{}\t{}\t{}\t{path}",
            m["queued_at"],
            name(&m["from_name"]),
            name(&m["to_name"]),
            path.rsplit('.').next().unwrap()
        );
    }
}

fn retry(cfg: &Settings, args: &[OsString]) -> ExitCode {
    let bin = bin_dir();
    let filter = match args {
        [] => None,
        [flag, s] if flag == "--to" && !s.is_empty() => Some(s),
        _ => {
            eprintln!("tmux-ask: usage: tmux-ask --retry [--to NAME]");
            return ExitCode::FAILURE;
        }
    };
    if !ok(&mut lib(&bin, "require_tmux")) {
        return ExitCode::FAILURE;
    }
    let mut id = None;
    if let Some(s) = filter {
        let p = text(lib(&bin, r#"find_pane "$1""#).arg(s));
        if p.is_empty() {
            println!("unplaced: receiver {} is absent", s.to_string_lossy());
            return ExitCode::SUCCESS;
        }
        if !pane::agent(&p) {
            return ExitCode::FAILURE;
        }
        id = Some(text(lib(&bin, r#"agent_get "$1" @agent_id"#).arg(p)));
    }
    let queued = r#"printf '%s\n' "$2"/*/new/*.msg "$2"/*/new/*.sending"#;
    let saved = r#"set +e; { find "$(dirname "$1")" "$1" -maxdepth 1 -name '*.undelivered' -type f 2>/dev/null
        find "$2"/*/new -maxdepth 1 -name '*.undelivered' -type f 2>/dev/null; } |
        awk '{ n=$0; sub(/^.*\//,"",n); print n "\t" $0 }' | sort | cut -f2-"#;
    for scan in [queued, saved] {
        for path in files(cfg, scan) {
            if !Path::new(&path).is_file() {
                continue;
            }
            let m = info(&path);
            if id
                .as_ref()
                .is_some_and(|i| i.is_empty() || i != &m["to_id"])
            {
                continue;
            }
            if scan == queued {
                restart(&path, &m);
            } else if !replace(cfg, &path, &m) {
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

fn deliver(peer: &str, path: &str) -> bool {
    let bin = bin_dir();
    if pane::attempt(&bin, peer, path, false) {
        return true;
    }
    pane::start(&bin, peer, Path::new(path));
    false
}

fn restart(path: &str, m: &Info) {
    let mut peer = m["to_pane"].clone();
    let file = path.strip_suffix(".sending").unwrap_or(path);
    let stem = file.strip_suffix(".msg").unwrap_or(file);
    if peer.is_empty() {
        if path.ends_with(".msg") && valid_message_id(stem.rsplit('/').next().unwrap()) {
            return;
        }
        peer = format!("%{}", stem.rsplit('-').next().unwrap());
    }
    deliver(&peer, &format!("{stem}.msg"));
}

fn replace(cfg: &Settings, path: &str, m: &Info) -> bool {
    if m["to_id"].is_empty() {
        println!("unplaced: {path} (legacy receiver identity cannot be established safely)");
        return true;
    }
    let bin = bin_dir();
    let peer = text(lib(&bin, r#"find_pane_by_id "$1""#).arg(&m["to_id"]));
    if peer.is_empty() {
        println!(
            "unplaced: {path} (receiver {} is absent)",
            name(&m["to_name"])
        );
        return true;
    }
    if !pane::agent(&peer) {
        println!("unplaced: {path} (receiver is a shell, not an agent)");
        return true;
    }
    if !Path::new(path).is_file() {
        return true;
    }
    let fields = META.map(|k| if k == "to_pane" { peer.as_str() } else { &m[k] });
    let file = text(
        lib(
            &bin,
            r#"printf '%s' "$(cat "$1")" | agents_core publish "${@:2}""#,
        )
        .arg(path)
        .arg(&cfg.root)
        .args(fields),
    );
    if file.is_empty() || !ok(lib(&bin, r#"agents_core mail retire "$1""#).arg(path)) {
        return false;
    }
    if deliver(&peer, &file) {
        println!("retried: {path}")
    } else {
        println!("queued retry: {path} -> {file}")
    }
    true
}
