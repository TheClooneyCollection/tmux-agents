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

/// One board through the renderer, in process, onto stdout.
fn render(data: &[u8], selected: &str, time: &str) -> Result<(), String> {
    let mut opts = crate::cmd::render::board::options();
    opts.selected = selected.as_bytes().to_vec();
    opts.now = ta_core::list::timefmt::number(time.as_bytes());
    let out = ta_core::board::render::render(data, &opts);
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(&out)
        .and_then(|()| stdout.flush())
        .map_err(err)
}
