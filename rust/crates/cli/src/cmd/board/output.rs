use super::*;
use ta_core::board::render::{self, Board as Frame};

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
    (boards, frames): (Vec<Value>, Vec<Frame>),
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
    frames_out(out, ctx, req, &frames, &selected)
}

fn frames_out(
    out: &mut dyn Write,
    ctx: &Context,
    req: &Request,
    frames: &[Frame],
    selected: &str,
) -> Result<(), String> {
    let view = req.view.as_str();
    let width = if ctx.snap.width < 2 {
        80
    } else {
        ctx.snap.width
    };
    if frames.is_empty() {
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
    let mut opts = req.render.clone();
    opts.selected = selected.as_bytes().to_vec();
    opts.now = ctx.now as f64;
    for (i, frame) in frames.iter().enumerate() {
        if i > 0 {
            let rule = "─".repeat(width);
            let written = match req.render.color {
                true => writeln!(out, "\n\x1b[2m{rule}\x1b[0m"),
                false => writeln!(out, "\n{rule}"),
            };
            written.and_then(|()| out.flush()).map_err(err)?;
        }
        out.write_all(&render::render(frame, &opts))
            .and_then(|()| out.flush())
            .map_err(err)?;
    }
    Ok(())
}
