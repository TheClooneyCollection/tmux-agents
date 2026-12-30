//! The `--pending`, `--retry` and `--retry-locked` modes of `bin/tmux-ask`
//! (M151 T97i). The queue scans are in [`scan`].

mod scan;

use super::deliver::host::{self, agent_get, find_pane, find_pane_by_id};
use crate::{fallback::bin_dir, units::Outcome};
use std::{
    ffi::{OsStr, OsString},
    fs,
    path::Path,
    process::ExitCode,
};
use ta_core::ids::valid_message_id;
use ta_store::{lock, mailbox::META};
use ta_tmux::deliver::{self as pane, ok, Settings};

pub fn run(args: &[OsString]) -> Outcome {
    let words = args
        .iter()
        .map(|s| s.to_str())
        .collect::<Option<Vec<_>>>()?;
    let mode = *words.first()?;
    if let Some(code) = host::initialize(&words, "--retry-locked") {
        return Some(code);
    }
    let cfg = pane::settings();
    if mode == "--retry-locked" {
        return Some(retry(&cfg, &args[1..]));
    }
    host::import(&cfg.queue, &cfg.root, "", "");
    if mode == "--pending" {
        pending(&cfg);
        return Some(ExitCode::SUCCESS);
    }
    Some(match host::require_tmux() {
        Ok(()) => retry_locked(&cfg, &args[1..]),
        Err(code) => code,
    })
}

/// `with_lock "$QUEUE/.retry.lock" --blocking "$here/tmux-ask"
/// --retry-locked ARGS...`.
fn retry_locked(cfg: &Settings, args: &[OsString]) -> ExitCode {
    let path = Path::new(&cfg.queue).join(".retry.lock");
    let held = match lock::with_lock(&path, true) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
            eprintln!("{e}");
            return ExitCode::from(libc::EINTR as u8);
        }
        Err(e) => {
            eprintln!("{}: {}", path.display(), ta_store::messages::strerror(&e));
            return ExitCode::from(e.raw_os_error().map_or(255, |c| c as u8));
        }
    };
    let ran = host::tmux_ask().arg("--retry-locked").args(args).status();
    drop(held);
    host::code(ran)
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
        for (key, value) in header(body.lines().next().unwrap_or_default()) {
            if let Some(value) = value.filter(|_| m[key].is_empty()) {
                m.insert(key, value.into());
            }
        }
    }
    m
}

/// The `kind`, `from_name` and `to_name` a legacy body's first line names,
/// as `queue_info`'s sed reads them: no value has a space, and the names
/// need a `]` after ` via tmux-ask`.
pub(super) fn header(line: &str) -> [(&'static str, Option<&str>); 3] {
    let mut found = [("kind", None), ("from_name", None), ("to_name", None)];
    let Some(h) = line.strip_prefix('[') else {
        return found;
    };
    found[0].1 = h.split_once(" from ").and_then(|(kind, _)| word(kind));
    let names = h
        .rsplit_once(" via tmux-ask")
        .filter(|(_, end)| end.contains(']'));
    if let Some((left, to)) = names.and_then(|(names, _)| names.rsplit_once(" to ")) {
        found[2].1 = word(to);
        found[1].1 = left.rsplit_once(" from ").and_then(|(_, from)| word(from));
    }
    found
}

fn word(s: &str) -> Option<&str> {
    (!s.contains(' ')).then_some(s)
}

fn name(s: &str) -> &str {
    if s.is_empty() {
        "unknown"
    } else {
        s
    }
}

fn pending(cfg: &Settings) {
    println!("time\tsender\treceiver\tstate\tpath");
    for path in scan::all(&cfg.queue, &cfg.root) {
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
    let filter = match args {
        [] => None,
        [flag, s] if flag == "--to" && !s.is_empty() => Some(s),
        _ => {
            eprintln!("tmux-ask: usage: tmux-ask --retry [--to NAME]");
            return ExitCode::FAILURE;
        }
    };
    if host::require_tmux().is_err() {
        return ExitCode::FAILURE;
    }
    let mut id = None;
    if let Some(s) = filter {
        let p = find_pane(&s.to_string_lossy()).unwrap_or_default();
        if p.is_empty() {
            println!("unplaced: receiver {} is absent", s.to_string_lossy());
            return ExitCode::SUCCESS;
        }
        if !pane::agent(&p) {
            return ExitCode::FAILURE;
        }
        id = Some(agent_get(&p, "@agent_id").unwrap_or_default());
    }
    let queued = scan::queued(&cfg.root);
    let saved = scan::saved(&cfg.queue, &cfg.root);
    for (restarting, paths) in [(true, queued), (false, saved)] {
        for path in paths {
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
            if restarting {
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
    let peer = find_pane_by_id(&m["to_id"]).unwrap_or_default();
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
    let mut body = fs::read(path).unwrap_or_default();
    while body.last() == Some(&b'\n') {
        body.pop();
    }
    let file = host::publish(&cfg.root, &fields, &body).unwrap_or_default();
    let retire = || {
        let args: [&OsStr; 3] = ["mail".as_ref(), "retire".as_ref(), path.as_ref()];
        ok(&mut host::core(&args))
    };
    if file.is_empty() || !retire() {
        return false;
    }
    if deliver(&peer, &file) {
        println!("retried: {path}")
    } else {
        println!("queued retry: {path} -> {file}")
    }
    true
}

#[cfg(test)]
mod tests {
    use super::header;

    #[test]
    fn legacy_header_names_need_the_closing_bracket_and_no_spaces() {
        let full = "[request from a-b to c via tmux-ask · m0123456789ab]";
        let got = [
            ("kind", Some("request")),
            ("from_name", Some("a-b")),
            ("to_name", Some("c")),
        ];
        assert_eq!(header(full), got);
        let open = "[request from a to c via tmux-ask and no bracket";
        let kind_only = [
            ("kind", Some("request")),
            ("from_name", None),
            ("to_name", None),
        ];
        assert_eq!(header(open), kind_only);
        let spaced = "[a request from x y to c d via tmux-ask]";
        assert_eq!(
            header(spaced),
            [("kind", None), ("from_name", None), ("to_name", None)]
        );
        assert_eq!(header("request from a to c via tmux-ask]")[0].1, None);
    }
}
