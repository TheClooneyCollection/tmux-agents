use super::{display, env, fail, io, script, target, tm, Command, Result, Stdio, Tmux, Write, P};
use std::{collections::HashSet, os::unix::fs::PermissionsExt};
use ta_tmux::options;

const FORMAT:&str="#{pane_id}\t#{session_name}:#{window_index}\t#{window_name}\t#{?@agent,#{@agent},(no name)}\t#{pane_current_command}\t#{?@activity,#{@activity},-}\t#{pane_current_path}\t#{session_name}\t#{window_id}\t#{?@shell,#{@shell},0}";
struct Row {
    rank: u8,
    window: String,
    id: String,
    name: String,
    cmd: String,
    project: String,
    link: &'static str,
    activity: String,
    here: bool,
}
fn panes(scope: &str, p: &str, fmt: &str) -> Result<String> {
    if scope == "all" {
        tm(&["list-panes", "-a", "-F", fmt])
    } else {
        tm(&["list-panes", "-t", p, "-F", fmt])
    }
}
fn collect(ps: &mut P, scope: &str, p: &str) -> Result<Vec<Row>> {
    let here = display(p, "#{window_id}");
    let peers = ps.get_peers(p);
    let home = env::var("HOME").unwrap_or_default();
    let mut result = vec![];
    let mut seen = HashSet::new();
    let raw = panes(scope, p, FORMAT)?;
    for line in raw.lines() {
        let f: Vec<_> = line.split('\t').collect();
        let [id, win, title, name, _, act, path, session, wid, shell] = f[..] else {
            continue;
        };
        if id == p || shell == "1" || !seen.insert(id) {
            continue;
        }
        let (cmd, project, hidden) = target::details(ps.tmux, id, session, path)?;
        let link = if peers.iter().any(|x| x == id) {
            "⇄ linked"
        } else {
            "-"
        };
        let activity = if act != "-" {
            act.into()
        } else if path == home || path.starts_with(&format!("{home}/")) {
            format!("~{}", &path[home.len()..])
        } else {
            path.into()
        };
        result.push(Row {
            rank: if hidden { 2 } else { u8::from(wid != here) },
            window: format!("{win}  {title}"),
            id: id.into(),
            name: name.into(),
            cmd,
            project,
            link,
            activity,
            here: wid == here,
        });
    }
    result.sort_by_key(|r| r.rank);
    Ok(result)
}
pub(super) fn list(ps: &mut P, p: &str) -> Result<()> {
    let data = collect(ps, "all", p)?;
    if data.is_empty() {
        println!("no other panes");
        return Ok(());
    }
    let mut last = "";
    for r in &data {
        if last != r.window {
            if !last.is_empty() {
                println!()
            }
            println!(
                "== {}{}",
                r.window,
                if r.here { "  (this window)" } else { "" }
            );
            last = &r.window;
        }
        println!(
            "  {:<5} {:<28} {:<18} {:<20} {}",
            r.id,
            r.name,
            r.cmd,
            r.project,
            if r.link == "-" { "" } else { "linked" }
        );
        println!("        {}", r.activity);
    }
    let name = ps.pane_name(p);
    println!(
        "\nConnect with: tmux-connect --from {} <name or pane id>",
        if name.is_empty() {
            "<your name>"
        } else {
            &name
        }
    );
    Ok(())
}
fn pipe(cmd: &mut Command, text: &str) -> Result<String> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| 127)?;
    let mut input = child.stdin.take().ok_or(1)?;
    let data = text.to_owned();
    let writer = std::thread::spawn(move || input.write_all(data.as_bytes()));
    let out = child.wait_with_output().map_err(|_| 1)?;
    let _ = writer.join();
    if !out.status.success() {
        return Err(1);
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
fn column(text: &str) -> Result<String> {
    pipe(Command::new("column").args(["-t", "-s", "\t"]), text)
}
pub(super) fn rows(ps: &mut P, scope: &str, p: &str) -> Result<String> {
    let data = collect(ps, scope, p)?;
    if data.is_empty() {
        return Ok(String::new());
    }
    let mut text = "NAME\tCOMMAND\tPROJECT\tLINK\n".to_owned();
    for r in &data {
        text += &format!("{}\t{}\t{}\t{}\n", r.name, r.cmd, r.project, r.link)
    }
    let table = column(&text)?;
    let mut lines = table.lines();
    let mut result = format!("ID {}\0", lines.next().unwrap_or_default());
    let mut last = "";
    for (r, line) in data.iter().zip(lines) {
        result += &format!("{} ", r.id);
        if last != r.window {
            result += &format!("\x1b[1;38;5;180m▸ {}\x1b[0m\n", r.window);
            last = &r.window;
        }
        result += &line.replacen("⇄ linked", "\x1b[38;5;114m⇄ linked\x1b[0m", 1);
        result += &format!("\n  \x1b[38;5;245m{}\x1b[0m\0", r.activity);
    }
    Ok(result)
}
pub(super) fn toggle(prompt: &str, p: &str) -> Result<()> {
    let (scope, next) = if prompt == "all windows> " {
        ("window", "this window> ")
    } else {
        ("all", "all windows> ")
    };
    tm(&["set-option", "-g", "@tmux_connect_scope", scope])?;
    println!(
        "change-prompt({next})+reload('{}' --rows {scope} '{p}')",
        script()
    );
    Ok(())
}
fn reset(ids: &str) {
    if let Ok(t) = Tmux::from_env() {
        for id in ids.split_whitespace() {
            let _ = t.run(&["set-option", "-pu", "-t", id, "window-style"]);
        }
    }
}
pub(super) fn clear() {
    reset(&env::var("TMUX_CONNECT_PANES").unwrap_or_default())
}
pub(super) fn highlight(p: &str) -> Result<()> {
    clear();
    let tmux = Tmux::from_env().map_err(|_| 1)?;
    let mut settings = options::settings(Some(&tmux));
    let key = "@tmux_agents_connect_highlight";
    let style = options::get(&mut settings, "TMUX_CONNECT_HIGHLIGHT", key, "bg=colour24");
    let style = style.to_string_lossy();
    if !p.is_empty() {
        tm(&["set-option", "-p", "-t", p, "window-style", style.as_ref()])?;
    }
    Ok(())
}
#[derive(Default)]
pub(super) struct Picker(String);
impl Drop for Picker {
    fn drop(&mut self) {
        reset(&self.0)
    }
}
impl Picker {
    pub(super) fn pick(&mut self, ps: &mut P, p: &str, all: bool) -> Result<Option<String>> {
        let all = all
            || tm(&["show-options", "-gqv", "@tmux_connect_scope"]).unwrap_or_default() == "all";
        let mut scope = if all { "all" } else { "window" };
        if !env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|dir| {
            dir.join("fzf")
                .metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        }) {
            return numbered(ps.tmux, scope, p).map(Some);
        }
        let mut text = rows(ps, scope, p)?;
        if text.is_empty() && !all {
            scope = "all";
            text = rows(ps, scope, p)?
        }
        if text.is_empty() {
            return fail("no other panes");
        }
        let prompt = if scope == "all" {
            "all windows> "
        } else {
            "this window> "
        };
        self.0 = tm(&["list-panes", "-a", "-F", "#{pane_id}"])?.replace('\n', " ") + " ";
        self.fzf(prompt, p, &text)
    }
    fn fzf(&self, prompt: &str, p: &str, text: &str) -> Result<Option<String>> {
        let path = script();
        let cmd = &mut Command::new("fzf");
        cmd.env("TMUX_CONNECT_PANES", &self.0).args([
            "--read0",
            "--ansi",
            &format!("--prompt={prompt}"),
            "--header-lines=1",
            "--with-nth=2..",
            "--reverse",
            "--no-sort",
            "--with-shell",
            "bash -c",
            "--preview",
            "tmux capture-pane -ep -J -t {1} -S -100",
            "--preview-window=right,45%,follow",
            "--footer",
            "enter connect · ^a this window / all windows",
            "--footer-border=rounded",
            "--bind",
            &format!("focus:execute-silent('{path}' --highlight {{1}})"),
            "--bind",
            &format!("ctrl-a:transform:'{path}' --toggle \"$FZF_PROMPT\" '{p}'"),
        ]);
        Ok(pipe(cmd, text)
            .ok()
            .map(|s| s.split_whitespace().next().unwrap_or_default().into()))
    }
}
fn numbered(tmux: &Tmux, scope: &str, p: &str) -> Result<String> {
    let raw = panes(
        scope,
        p,
        "#{pane_id}\t#{?@agent,#{@agent},-}\t#{pane_current_command}\t#{b:pane_current_path}\t#{session_name}:#{window_index}.#{pane_index}\t#{?@shell,#{@shell},0}",
    )?;
    let mut seen = HashSet::new();
    let mut ids = vec![];
    let mut text = "ID\tNAME\tCOMMAND\tDIR\tWHERE\n".to_owned();
    for row in raw.lines() {
        let f: Vec<_> = row.split('\t').collect();
        let [id, name, _, dir, loc, shell] = f[..] else {
            continue;
        };
        if id == p || shell == "1" || !seen.insert(id) {
            continue;
        }
        let cmd = target::agent_command(tmux, id)?;
        text += &format!("{id}\t{name}\t{cmd}\t{dir}\t{loc}\n");
        ids.push(id);
    }
    if ids.is_empty() {
        return fail("no other panes in this window (try --all)");
    }
    for (i, line) in column(&text)?.lines().enumerate() {
        if i == 0 {
            eprintln!("{line}")
        } else {
            eprintln!("{i:>2}) {line}")
        }
    }
    eprint!("Connect to #: ");
    let mut s = String::new();
    io::stdin().read_line(&mut s).map_err(|_| 1)?;
    if !s.ends_with('\n') {
        return Err(1);
    }
    let n = match s.trim() {
        "" => return Ok(ids.join("\n")),
        "$" => ids.len(),
        value => value.parse::<usize>().unwrap_or(0),
    };
    Ok(ids
        .get(n.wrapping_sub(1))
        .copied()
        .unwrap_or_default()
        .into())
}
