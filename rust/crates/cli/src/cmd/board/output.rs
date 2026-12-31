use super::*;

pub(super) fn empty(
    out: &mut dyn Write,
    view: &str,
    detailed: bool,
    cwd: io::Result<PathBuf>,
) -> Result<(), String> {
    if detailed {
        let view = json::dumps(&string(view));
        writeln!(out, r#"{{"projects":[],"view":{view}}}"#).map_err(err)
    } else {
        let here = cwd.map_err(err)?;
        writeln!(
            out,
            "board: cannot resolve a project for {}",
            here.display()
        )
        .map_err(err)
    }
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
    out: &mut dyn Write,
    ctx: &Context,
    req: &Request,
    boards: Vec<Value>,
) -> Result<(), String> {
    let (view, opt) = (req.view.as_str(), &req.opt);
    let (selected, total) = selection(&boards, opt);
    if let Some(file) = &req.selection {
        let key = if selected.is_empty() { "-" } else { &selected };
        fs::write(file, encode(&format!("{key} {total}\n"))).map_err(err)?;
    }
    if opt.detailed {
        let mut val = ta_core::json::object(vec![
            ("view".into(), string(view)),
            ("projects".into(), Value::Array(boards)),
        ]);
        normalize(&mut val);
        return writeln!(out, "{}", json::dumps(&val)).map_err(err);
    }
    frames(out, ctx, req, &boards, &selected)
}
fn frames(
    out: &mut dyn Write,
    ctx: &Context,
    req: &Request,
    boards: &[Value],
    selected: &str,
) -> Result<(), String> {
    let view = req.view.as_str();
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
        let msg: String = msg.chars().take(width).collect();
        writeln!(out, "{msg}").map_err(err)?;
    }
    let time = ctx.now.to_string();
    for (i, b) in boards.iter().enumerate() {
        if i > 0 {
            let rule = "─".repeat(width);
            let written = match req.render.color {
                true => writeln!(out, "\n\x1b[2m{rule}\x1b[0m"),
                false => writeln!(out, "\n{rule}"),
            };
            written.and_then(|()| out.flush()).map_err(err)?;
        }
        let mut lines = ctx.snap.base.clone();
        lines.extend(items(b, "data").iter().filter_map(|v| match v {
            Value::String(s) => Some(s.clone()),
            _ => None,
        }));
        let data = encode(&(lines.join("\n") + "\n"));
        render(out, &req.render, &data, selected, &time)?;
    }
    Ok(())
}

/// One board through the renderer, in process, onto `out`.
fn render(
    out: &mut dyn Write,
    opts: &ta_core::board::render::Options,
    data: &[u8],
    selected: &str,
    time: &str,
) -> Result<(), String> {
    let mut opts = opts.clone();
    opts.selected = selected.as_bytes().to_vec();
    opts.now = ta_core::list::timefmt::number(time.as_bytes());
    let frame = ta_core::board::render::render(data, &opts);
    out.write_all(&frame)
        .and_then(|()| out.flush())
        .map_err(err)
}
