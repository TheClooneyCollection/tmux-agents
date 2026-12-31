use super::*;
use std::{fs, path::PathBuf};
use ta_core::launch::codex_mcp_pins;
use ta_tmux::cmd::Tmux;
fn warnings(settings: &mut ta_core::settings::Settings<impl FnMut() -> Vec<u8>>) {
    let home = env::var("HOME").unwrap_or_default();
    let mut dirs = vec![format!("{home}/.claude"), format!("{home}/.codex")];
    if let Ok(c) = env::var("CODEX_HOME") {
        if !c.is_empty() {
            dirs.push(c)
        }
    }
    let homes = options::codex_homes(None, settings);
    for entry in homes.to_string_lossy().split_whitespace() {
        if let Some((_, dir)) = entry.split_once('=') {
            if !dir.is_empty() {
                dirs.push(dir.into())
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    for root in dirs {
        let dir = format!("{root}/skills");
        if !seen.insert(dir.clone()) {
            continue;
        }
        let mut links: Vec<_> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|f| f.file_name().to_string_lossy().starts_with("tmux-agents"))
            .map(|f| f.path())
            .collect();
        links.sort();
        links.push(Path::new(&dir).join("agent-chain"));
        for link in links {
            if link.is_symlink() && !link.exists() {
                eprintln!("tmux-agents: warning: broken skill symlink: {}; rerun install.sh from the installation checkout to repair it.",link.display())
            }
        }
    }
}
pub(super) fn layout(on: bool) -> Result<()> {
    let main = "@tmux_agents_main_format";
    let mut settings = options::settings(None);
    if !on {
        let saved = get(main)?;
        if !saved.is_empty() {
            set(FORMAT, &saved)?;
            tm(&["set-option", "-gu", "status-format[1]"])?;
            set("status", "on")?;
        }
        return Ok(());
    }
    warnings(&mut settings);
    let current = tm(&["show-options", "-gv", FORMAT])?;
    if !current.contains("tmux-agents --chip") && !current.contains("@chip") {
        set(main, &current)?
    }
    let saved = get(main)?;
    let fps = options::get(&mut settings, "", "@tmux_agents_chip_fps", "10");
    set("status-format[1]", &saved)?;
    if fps.to_string_lossy().parse::<i64>().is_ok_and(|v| v > 1) {
        set(
            FORMAT,
            &format!("#{{@chip}}#({} --chip-ensure)", line("tmux-agents")),
        )?;
        start()?;
    } else {
        set(FORMAT, &format!("#({} --chip)", line("tmux-agents")))?;
    }
    set("status", "2")
}
fn validate(a: &str, b: &str) -> Result<()> {
    if !a.is_empty() && a == b {
        return Err(Error::Die(format!(
            "shell and command shortcuts both use '{a}'; choose distinct keys or set one to none"
        )));
    }
    let table = format!("tmux-agents-bind-{}", std::process::id());
    let clear = ["unbind-key", "-a", "-T", &table];
    for k in [a, b] {
        if !k.is_empty() && tm(&["bind-key", "-T", &table, k, "display-message", ""]).is_err() {
            quiet(&clear);
            return Err(Error::Die(format!(
                "invalid shell or command shortcut: {k}"
            )));
        }
    }
    let list = |k: &str| tm(&["list-keys", "-T", &table, k]).unwrap_or_default();
    if !a.is_empty() && !b.is_empty() && list(a) == list(b) {
        tm(&clear)?;
        return Err(Error::Die("shell and command shortcuts resolve to the same key; choose distinct keys or set one to none".into()));
    }
    quiet(&clear);
    Ok(())
}
pub(super) fn install() -> Result<()> {
    let mut settings = options::settings(None);
    let mut key = |e, k, d| {
        let s = options::get(&mut settings, e, k, d)
            .to_string_lossy()
            .into_owned();
        if s == "none" {
            String::new()
        } else {
            s
        }
    };
    let shell = key("TMUX_AGENTS_SHELL_KEY", "@tmux_agents_shell_key", "S");
    let command = key("TMUX_AGENTS_COMMAND_KEY", "@tmux_agents_command_key", "C-s");
    validate(&shell, &command)?;
    let keys = [("shell", shell, ""), ("command", command, " --pick")];
    for (kind, _, _) in &keys {
        let old = get(&format!("@tmux_agents_{kind}_bound_key"))?;
        let installed = get(&format!("@tmux_agents_{kind}_bound_command"))?;
        if !old.is_empty()
            && !installed.is_empty()
            && quiet(&["list-keys", "-T", "prefix", &old]) == installed
        {
            tm(&["unbind-key", "-T", "prefix", &old])?;
        }
    }
    for (kind, k, pick) in keys {
        let mut installed = String::new();
        if !k.is_empty() {
            let cmd = format!(
                "{}{pick} --client '#{{client_name}}' --pane '#{{pane_id}}'",
                line("tmux-shell")
            );
            tm(&["bind-key", "-T", "prefix", &k, "run-shell", "-b", &cmd])?;
            installed = tm(&["list-keys", "-T", "prefix", &k])?;
        }
        set(&format!("@tmux_agents_{kind}_bound_key"), &k)?;
        set(&format!("@tmux_agents_{kind}_bound_command"), &installed)?;
    }
    Ok(())
}
pub(super) fn daemon() -> Result<()> {
    use std::{thread::sleep, time::Duration};
    let me = std::process::id().to_string();
    let pid = get(PID)?;
    if pid != me && alive(&pid) {
        return Ok(());
    }
    set(PID, &me)?;
    sleep(Duration::from_millis(300));
    if get(PID)? != me {
        return Ok(());
    }
    let dir = format!("/tmp/tmux-agents-{}", unsafe { libc::getuid() });
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(log) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(format!("{dir}/chip-daemon.log"))
    {
        use std::os::fd::AsRawFd;
        unsafe {
            libc::dup2(log.as_raw_fd(), 2);
        }
    }
    let mut settings = options::settings(None);
    let fps = options::get(&mut settings, "", "@tmux_agents_chip_fps", "10")
        .to_string_lossy()
        .parse::<u64>()
        .unwrap_or(10)
        .clamp(1, 30);
    animate(fps, &mut settings)
}
fn animate(
    fps: u64,
    settings: &mut ta_core::settings::Settings<impl FnMut() -> Vec<u8>>,
) -> Result<()> {
    use std::{thread::sleep, time::Duration};
    let (mut last, mut template) = (0, String::new());
    let mut frames = display::FRAMES.iter().cycle();
    let reason = loop {
        let t = now();
        if last != t {
            if !quiet(&["show-options", "-gv", FORMAT]).contains("@chip") {
                break "chip line";
            }
            template = display::chip(&mut super::live::Live(settings), Some("@@SPIN@@"))
                .unwrap_or_default();
            last = t;
        }
        let line = template.replace("@@SPIN@@", frames.next().unwrap());
        if !ta_tmux::cmd::command()
            .args(["set-option", "-g", "@chip", &line])
            .output()
            .is_ok_and(|o| o.status.success())
        {
            break "tmux server";
        }
        for c in quiet(&["list-clients", "-F", "#{client_name}"]).split_whitespace() {
            quiet(&["refresh-client", "-S", "-t", c]);
        }
        sleep(Duration::from_millis((1000 + fps / 2) / fps));
    };
    let date = Command::new("date")
        .arg("+%F %T")
        .output()
        .map(|o| o.stdout)
        .unwrap_or_default();
    eprintln!(
        "{} {reason} gone, exiting",
        String::from_utf8_lossy(&date).trim()
    );
    for k in [PID, "@chip"] {
        quiet(&["set-option", "-gu", k]);
    }
    Ok(())
}
pub(super) fn pins(kind: &str) -> Result<()> {
    let pane = env::var("TMUX_PANE").unwrap_or_default();
    if !ta_core::state::valid_pane(pane.as_bytes()) {
        return Err(Error::Fail);
    }
    let tmux = Tmux::from_env_or_plain();
    let id = crate::adapters::ensure_agent_id(&tmux, &pane, true).ok_or(Error::Fail)?;
    let homes = options::codex_homes(None, &mut options::settings(None));
    for (key, v) in [
        ("TMUX", env::var("TMUX").unwrap_or_default()),
        ("TMUX_PANE", pane),
        ("TMUX_AGENTS_ID", id.clone()),
        (
            "TMUX_AGENTS_CODEX_HOMES",
            homes.to_string_lossy().into_owned(),
        ),
        (
            "TMUX_AGENTS_KIND",
            if kind.is_empty() { "codex" } else { kind }.into(),
        ),
    ] {
        println!(
            "-c\nshell_environment_policy.set.{key}={}",
            dumps(&Value::String(v))
        );
    }
    let home = env::var_os("CODEX_HOME").filter(|h| !h.is_empty());
    let home = home.map_or_else(|| Path::new(&var("HOME")).join(".codex"), PathBuf::from);
    let config = home.join("config.toml");
    let config = config.is_file().then(|| fs::read(&config).ok()).flatten();
    let tmux = env::var_os("TMUX");
    let pane = env::var_os("TMUX_PANE");
    let pins = codex_mcp_pins(
        config.as_deref(),
        tmux.as_deref(),
        pane.as_deref(),
        id.as_ref(),
    );
    for line in pins.ok_or(Error::Fail)? {
        println!("{}", line.to_string_lossy());
    }
    Ok(())
}
fn var(name: &str) -> String {
    env::var(name).unwrap_or_default()
}
