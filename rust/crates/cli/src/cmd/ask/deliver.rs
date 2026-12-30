use crate::{fallback::bin_dir, units::Outcome};
use std::{ffi::OsString, fs, path::Path, process::ExitCode};
use ta_store::mailbox;
use ta_tmux::deliver::{self as pane, lib, ok, text, Settings};

const BOUNCE: &str = r#"printf '%s' "$4" | agents_core publish "$1" "" "$2" "" tmux-ask "$3" "$(agent_get "$3" @agent)" notice "$(date +%s)" "$(new_message_id)" "" """#;

pub fn run(args: &[OsString]) -> Outcome {
    let args = args
        .iter()
        .map(|s| s.to_str())
        .collect::<Option<Vec<_>>>()?;
    let (mode, p, source) = match args.as_slice() {
        ["--kick", p, ..] => ("--kick", *p, ""),
        [mode, p, file, ..] => (*mode, *p, *file),
        _ => return None,
    };
    if let Some(code) = pane::initialize(&bin_dir(), &args) {
        return Some(code);
    }
    let Some(cfg) = pane::settings(&bin_dir()) else {
        return Some(ExitCode::FAILURE);
    };
    pane::watch_signals();
    let success = match mode {
        "--kick" => {
            kick(&cfg, p);
            true
        }
        "--deliver" => {
            worker(&cfg, p, source);
            true
        }
        _ => locked(&cfg, p, source, args.get(3).is_some_and(|k| *k != "0")),
    };
    Some(pane::exit_status(success))
}

fn files(dir: &str) -> Vec<String> {
    let mut paths: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.path().into_os_string().into_string().ok())
        .collect();
    paths.sort();
    paths
}

fn import(cfg: &Settings, held: &str, skip: &str) {
    if !files(&cfg.queue).iter().any(|f| {
        [".msg", ".sending", ".undelivered"]
            .iter()
            .any(|s| f.ends_with(s))
            && Path::new(f).is_file()
    }) {
        return;
    }
    let result = lib(&bin_dir(), r#"agents_core import "$@""#)
        .args([&cfg.queue, &cfg.root, held])
        .output();
    if let Ok(out) = &result {
        eprint!("{}", String::from_utf8_lossy(&out.stderr));
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            if let Some((peer, relative)) = line.split_once('\t') {
                let file = Path::new(&cfg.root).join(relative);
                if file.file_name() != Path::new(skip).file_name()
                    && !pane::start(&bin_dir(), peer, &file)
                {
                    eprintln!("notice retained at {}", file.display());
                }
            }
        }
    }
    if !result.is_ok_and(|o| o.status.success()) {
        eprintln!("tmux-ask: could not finish importing {}", cfg.queue)
    }
}

fn queued(dir: &str, p: &str) -> Vec<String> {
    let suffix = format!("-{}", p.trim_start_matches('%'));
    files(dir)
        .into_iter()
        .filter(|f| {
            let stem = f.strip_suffix(".sending").unwrap_or(f);
            let base = stem.strip_suffix(".msg").unwrap_or(stem);
            base != f && base.ends_with(&suffix) && Path::new(f).is_file()
        })
        .collect()
}

fn kick(cfg: &Settings, p: &str) {
    import(cfg, "", "");
    for id in files(&cfg.root) {
        if pane::interrupted() {
            break;
        }
        for path in queued(&format!("{id}/new"), p) {
            let file = path.strip_suffix(".sending").unwrap_or(&path);
            let stem = file.strip_suffix(".msg").unwrap_or(file);
            pane::attempt(&bin_dir(), p, &format!("{stem}.msg"), true);
        }
    }
}

fn worker(cfg: &Settings, p: &str, source: &str) {
    let mut path = source.to_owned();
    if Path::new(source).parent() == Some(Path::new(&cfg.queue)) {
        import(cfg, "", source);
        let name = source.rsplit('/').next().unwrap();
        let Some(new) = files(&cfg.root)
            .iter()
            .map(|d| format!("{d}/new/{name}"))
            .find(|s| Path::new(s).is_file())
        else {
            return;
        };
        path = new;
    }
    pane::poll(&bin_dir(), cfg, p, &path)
}

fn refresh(cfg: &Settings, p: &str, dir: &str) {
    let now = pane::now();
    let oldest = queued(dir, p)
        .iter()
        .filter(|f| !f.ends_with(".msg.sending"))
        .filter_map(|f| f.rsplit('/').next()?.split('-').next()?.parse::<i64>().ok())
        .filter(|stamp| now - stamp >= cfg.threshold)
        .min();
    pane::waiting(
        &bin_dir(),
        p,
        &oldest.map(|s| s.to_string()).unwrap_or_default(),
    );
}

type Meta = std::collections::HashMap<String, String>;

fn metadata(file: &Path) -> Meta {
    let mut m: Meta = mailbox::META
        .iter()
        .map(|key| (key.to_string(), String::new()))
        .collect();
    let raw = fs::read_to_string(file.with_extension("meta")).unwrap_or_default();
    for line in raw.split_inclusive('\n') {
        if let Some((k, v)) = line.strip_suffix('\n').and_then(|s| s.split_once('=')) {
            if let Some(item) = m.get_mut(k) {
                *item = v.to_owned()
            }
        }
    }
    if ["from_name", "to_name", "kind"]
        .iter()
        .any(|k| m[*k].is_empty())
    {
        let body = fs::read_to_string(file).unwrap_or_default();
        for (key, value) in super::pending::header(body.lines().next().unwrap_or_default()) {
            if let Some(value) = value.filter(|_| m[key].is_empty()) {
                m.insert(key.into(), value.into());
            }
        }
    }
    m
}

fn nonempty<'a>(value: &'a str, default: &'a str) -> &'a str {
    if value.is_empty() {
        default
    } else {
        value
    }
}

fn bounce(cfg: &Settings, file: &Path, m: &Meta, reason: &str) -> bool {
    if mailbox::transition(file, "bounce", "").is_err() {
        return false;
    }
    let kept = file.with_extension("undelivered");
    let kind = nonempty(&m["kind"], "message");
    let target = nonempty(&m["to_name"], &m["to_pane"]);
    let mut msg = format!(
        "your {kind} to {target} wasn't delivered: {target} {reason}. The text is kept at {}.",
        kept.display()
    );
    let bin = bin_dir();
    if ta_core::ids::valid_agent_id(&m["to_id"])
        && !text(lib(&bin, "record_get \"$1\" id").arg(&m["to_id"])).is_empty()
    {
        msg.push_str(&format!(
            " It will be delivered if {} is reopened; you needn't resend it.",
            m["to_name"]
        ));
    }
    let sender =
        text(lib(&bin, r#"if [ -n "$1" ]; then find_pane_by_id "$1"; fi"#).arg(&m["from_id"]));
    if sender.is_empty()
        || m["from_name"] == "tmux-ask"
        || text(lib(&bin, "agent_get \"$1\" @shell").arg(&sender)) == "1"
    {
        pane::toast("10000", &format!("tmux-ask: {msg}"));
        return true;
    }
    let path = text(lib(&bin, BOUNCE).args([&cfg.root, &m["from_id"], &sender, &msg]));
    if path.is_empty() {
        eprintln!(
            "bounce could not be queued; original retained at {}",
            kept.display()
        );
        return false;
    }
    if !pane::start(&bin, &sender, Path::new(&path)) {
        eprintln!("notice retained at {path}")
    }
    true
}

fn locked(cfg: &Settings, p: &str, path: &str, kick: bool) -> bool {
    let Some((dir, _)) = path.rsplit_once('/') else {
        return true;
    };
    if dir == cfg.queue {
        import(cfg, p, "");
        return true;
    }
    if !path
        .strip_prefix(&format!("{}/", cfg.root))
        .is_some_and(|s| s.contains("/new/"))
        || !path.ends_with(".msg")
    {
        return true;
    }
    let file = Path::new(path);
    if queued(dir, p).iter().any(|f| f.ends_with(".sending"))
        && mailbox::transition(file, "recover", p).is_err()
    {
        return false;
    }
    !file.is_file() || deliver(cfg, p, path, dir, kick)
}

fn deliver(cfg: &Settings, p: &str, path: &str, dir: &str, kick: bool) -> bool {
    let file = Path::new(path);
    let m = metadata(file);
    let id = &m["to_id"];
    if !id.is_empty() && dir != format!("{}/{id}/new", cfg.root) {
        eprintln!("tmux-ask: mailbox identity mismatch: {path}");
        return false;
    }
    if !pane::agent(p) {
        return bounce(cfg, file, &m, "is a shell, not an agent");
    }
    if id.is_empty() || !pane::matches_id(&bin_dir(), p, id) {
        return bounce(cfg, file, &m, "is gone");
    }
    let older = |f: &String| f.as_str() < path && !f.ends_with(".msg.sending");
    if queued(dir, p).iter().any(older)
        || (!kick && (pane::in_mode(p) || pane::typing(p, cfg.idle)))
        || pane::in_mode(p)
    {
        refresh(cfg, p, dir);
        return false;
    }
    if !submit(cfg, p, file, &m) {
        return false;
    }
    refresh(cfg, p, dir);
    true
}

fn submit(cfg: &Settings, p: &str, file: &Path, m: &Meta) -> bool {
    if mailbox::transition(file, "claim", p).is_err() {
        return false;
    }
    let registry = Path::new(&cfg.root).with_file_name("registry");
    if !pane::paste(p, &file.with_extension("sending"), &cfg.delay)
        || pane::interrupted()
        || !ok(lib(&bin_dir(), "agents_core delivered \"$@\"")
            .arg(file)
            .arg(registry)
            .args([p, &m["kind"], &m["from_id"]]))
    {
        let _ = mailbox::transition(file, "release", p);
        return false;
    }
    ok(
        lib(&bin_dir(), "turn_message_delivered \"$@\" || true").args([
            p,
            &m["kind"],
            &m["message_id"],
        ]),
    );
    true
}

#[cfg(test)]
mod tests {
    use super::metadata;
    use std::fs;

    #[test]
    fn legacy_body_header_without_closing_bracket_names_nobody() {
        let dir = std::env::temp_dir().join(format!("ta-deliver-meta-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let body = dir.join("100-x.msg");
        fs::write(&body, "[request from a to c via tmux-ask no bracket\nhi\n").unwrap();
        let m = metadata(&body);
        let names = (
            m["kind"].as_str(),
            m["from_name"].as_str(),
            m["to_name"].as_str(),
        );
        assert_eq!(names, ("request", "", ""));
        fs::write(&body, "[note from a to c via tmux-ask]\nhi\n").unwrap();
        let m = metadata(&body);
        let names = (
            m["kind"].as_str(),
            m["from_name"].as_str(),
            m["to_name"].as_str(),
        );
        assert_eq!(names, ("note", "a", "c"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
