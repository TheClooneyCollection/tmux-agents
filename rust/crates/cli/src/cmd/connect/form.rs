use super::{display, fail, ok, pane_command, tm, Result, P};
use std::{
    io::{self, IsTerminal},
    process::Command,
};
use ta_core::names;
use ta_tmux::{
    lifecycle::RENAME_PROGRAM,
    panes::{Error, Host},
};

// A named pane is renamed, an unnamed one named.
fn assign(p: &mut P, id: &str, n: &str) -> Result<()> {
    if p.pane_name(id).is_empty() {
        return ok(p.set_name(id, n));
    }
    // Dies inside the rename lock print as bash's `rename` child.
    p.rename_agent(id, n).map_err(|e| {
        if let Error::Die(msg) = e {
            eprintln!("{RENAME_PROGRAM}: {msg}")
        }
        1
    })
}
// `suggest_name PANE TAKEN`.
fn suggest(p: &mut P, id: &str, taken: &str) -> String {
    let kind = p.host.name_kind(id);
    let path = display(id, "#{pane_current_path}");
    let names = tm(&["list-panes", "-a", "-F", "#{@agent}"]).unwrap_or_default();
    let mut names: Vec<&str> = names.lines().collect();
    names.push(taken);
    names::suggest_name(&kind, &path, &p.env.home, &names)
}
struct Field<'a> {
    id: &'a str,
    label: String,
    value: String,
}
pub(super) fn name(p: &mut P, me: &str, peer: &str, explicit: &str, agent: bool) -> Result<()> {
    if !explicit.is_empty() {
        assign(p, me, explicit)?
    }
    let mut fields = vec![];
    let mut taken = String::new();
    for (id, label) in [(me, "this "), (peer, "other")] {
        if !p.pane_name(id).is_empty() {
            continue;
        }
        let cmd = pane_command(p.tmux, id)?;
        let value = suggest(p, id, &taken);
        taken.clone_from(&value);
        fields.push(Field {
            id,
            label: format!("{label} {id} ({cmd})"),
            value,
        });
    }
    if fields.is_empty() {
        return Ok(());
    }
    if !agent {
        edit(&mut fields)?
    }
    for f in fields {
        if !agent {
            assign(p, f.id, &f.value)?;
            continue;
        }
        let n = ok(p.auto_name(f.id, true))
            .or_else(|_| fail(&format!("couldn't give pane {} a name", f.id)))?;
        if f.id == me {
            println!("this pane had no name, so it is now \"{n}\"; pass --from {n} from now on")
        } else {
            println!("named {} ({}) \"{n}\"", f.id, pane_command(p.tmux, f.id)?)
        }
    }
    Ok(())
}
fn draw(fields: &[Field], cur: usize, prev: usize) {
    if prev > 0 {
        eprint!("\x1b[{prev}A")
    }
    for (i, f) in fields.iter().enumerate() {
        if i > 0 {
            eprintln!()
        }
        eprint!("\r\x1b[K");
        if i == cur {
            eprint!("\x1b[1m> {}: {}\x1b[0m", f.label, f.value)
        } else {
            eprint!("  {}: {}", f.label, f.value)
        }
    }
    let up = fields.len() - 1 - cur;
    if up > 0 {
        eprint!("\x1b[{up}A")
    }
    eprint!(
        "\r\x1b[{}C",
        fields[cur].label.chars().count() + fields[cur].value.chars().count() + 4
    );
}
// Bash read restores the terminal after each key, including on interruption.
fn key(count: usize) -> String {
    let args = if count == 1 {
        "IFS= read -rsn1 k && printf %s \"$k\""
    } else {
        "IFS= read -rsn2 -t 1 k && printf %s \"$k\""
    };
    let Ok(out) = Command::new("bash")
        .args(["-c", args])
        .stdin(std::process::Stdio::inherit())
        .output()
    else {
        return String::new();
    };
    String::from_utf8_lossy(&out.stdout).into_owned()
}
fn edit(fields: &mut [Field]) -> Result<()> {
    if !io::stdin().is_terminal() {
        for f in fields {
            let mut s = String::new();
            io::stdin().read_line(&mut s).map_err(|_| 1)?;
            let value = s.trim_matches([' ', '\t', '\n']);
            if s.ends_with('\n') && !value.is_empty() {
                f.value = value.into()
            }
        }
        return Ok(());
    }
    eprintln!("Names (↑/↓ switch, type to edit, Enter to accept):");
    let mut cur = 0usize;
    draw(fields, cur, 0);
    loop {
        let prev = cur;
        match key(1).as_str() {
            "" => break,
            "\t" => cur = (cur + 1) % fields.len(),
            "\x7f" | "\x08" => {
                fields[cur].value.pop();
            }
            "\x15" => fields[cur].value.clear(),
            "\x1b" => match key(2).as_str() {
                "[A" | "OA" => cur = cur.saturating_sub(1),
                "[B" | "OB" => cur = (cur + 1).min(fields.len() - 1),
                _ => {}
            },
            s if !s.chars().any(char::is_control) => fields[cur].value.push_str(s),
            _ => {}
        }
        draw(fields, cur, prev)
    }
    let down = fields.len() - 1 - cur;
    if down > 0 {
        eprint!("\x1b[{down}B")
    }
    eprintln!();
    Ok(())
}
