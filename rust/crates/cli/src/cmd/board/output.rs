use super::*;
use std::io::{self, Write};

pub(super) fn empty(view: &str, detailed: bool) -> Result<(), String> {
    if detailed {
        println!(
            r#"{{"projects":[],"view":{}}}"#,
            json::dumps(&string(view), Style::Default)
        );
    } else {
        println!(
            "board: cannot resolve a project for {}",
            env::current_dir().map_err(err)?.display()
        )
    }
    Ok(())
}

fn normalize(v: &mut Value) {
    match v {
        Value::String(s) if s.contains('\0') => {
            *s = String::from_utf8_lossy(&encode(s)).into_owned()
        }
        Value::Array(a) => a.iter_mut().for_each(normalize),
        Value::Object(a) => a.iter_mut().for_each(|(_, x)| normalize(x)),
        _ => (),
    }
}

pub(super) fn write(
    ctx: &Context,
    view: &str,
    boards: Vec<Value>,
    opt: &Options,
) -> Result<(), String> {
    let (selected, total) = selection(&boards, opt);
    if let Some(file) = nonempty("BOARD_SELECTION_FILE") {
        let key = if selected.is_empty() { "-" } else { &selected };
        fs::write(file, encode(&format!("{key} {total}\n"))).map_err(err)?;
    }
    if opt.detailed {
        let mut val = Value::Object(vec![
            ("view".into(), string(view)),
            ("projects".into(), Value::Array(boards)),
        ]);
        normalize(&mut val);
        println!("{}", json::dumps(&val, Style::Compact));
        return Ok(());
    }
    frames(ctx, view, &boards, &selected)
}
fn frames(ctx: &Context, view: &str, boards: &[Value], selected: &str) -> Result<(), String> {
    let width = if ctx.snap.width < 2 {
        80
    } else {
        ctx.snap.width
    };
    if boards.is_empty() {
        let msg = match view {
            "current-running" => format!(
                "Nothing running in {} · c full project · A projects",
                ctx.current
            ),
            "running" => "Nothing running right now".into(),
            _ => return Ok(()),
        };
        println!("{}", msg.chars().take(width).collect::<String>());
    }
    let time = now().to_string();
    for (i, b) in boards.iter().enumerate() {
        if i > 0 {
            let rule = "─".repeat(width);
            if var("BOARD_COLOR") == "1" {
                println!("\n\x1b[2m{rule}\x1b[0m")
            } else {
                println!("\n{rule}")
            }
            io::stdout().flush().map_err(err)?;
        }
        let mut lines = ctx.snap.base.clone();
        lines.extend(items(b, "data").iter().filter_map(|v| match v {
            Value::String(s) => Some(s.clone()),
            _ => None,
        }));
        render(&encode(&(lines.join("\n") + "\n")), selected, &time)?;
    }
    Ok(())
}

fn render(data: &[u8], selected: &str, time: &str) -> Result<(), String> {
    let mut child = renderer()?
        .env_remove("TMUX_AGENTS_RUST_SKIP")
        .env("BOARD_SELECTED", selected)
        .env("LIST_NOW", time)
        .env("LIST_BOARD", "1")
        .env("LC_ALL", "C")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(err)?;
    let result = child.stdin.take().unwrap().write_all(data);
    let status = child.wait().map_err(err)?;
    if !status.success() {
        return Err(format!("renderer exited with {status}"));
    }
    result.map_err(err)
}

// Preserve mixed unit selections without sourcing impl.sh.
fn renderer() -> Result<Command, String> {
    use std::os::unix::fs::PermissionsExt;
    let units = env::var("TMUX_AGENTS_RUST").unwrap_or_else(|_| {
        let config = nonempty("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(var("HOME")).join(".config"));
        fs::read_to_string(config.join("tmux-agents/rust"))
            .unwrap_or_default()
            .split('\n')
            .next()
            .unwrap_or_default()
            .into()
    });
    let dir = bin_dir();
    if units == "all" || units.split(' ').any(|name| name == "render") {
        let exe = nonempty("TMUX_AGENTS_RS")
            .map(PathBuf::from)
            .unwrap_or_else(|| dir.join("tmux-agents-rs"));
        if exe
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        {
            let mut cmd = Command::new(exe);
            cmd.arg("render").env("TMUX_AGENTS_RUST_DIR", dir);
            return Ok(cmd);
        }
        if var("TMUX_AGENTS_RUST_STRICT") == "1" {
            eprintln!("tmux-agents: render requires executable {}", exe.display());
            return Err("renderer exited with exit status: 1".into());
        }
    }
    let mut cmd = Command::new("awk");
    cmd.arg("-f").arg(dir.join("tmux-agents-list.awk"));
    Ok(cmd)
}
