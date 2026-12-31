use super::*;
pub(super) const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const RED: &str = "fg=white,bg=red,bold";
const GOLD: &str = "fg=black,bg=colour214,bold";
const STYLES: [&str; 8] = [
    RED,
    GOLD,
    GOLD,
    "fg=colour117",
    "fg=colour244",
    "fg=colour114",
    "fg=colour240",
    "fg=colour252",
];
#[derive(Clone, Copy, PartialEq)]
enum State {
    Perm,
    Needs,
    Message,
    Work,
    Idle,
    Done,
    Exited,
    Untracked,
}
use State::*;
struct Row {
    project: String,
    name: String,
    state: State,
    act: String,
    since: u64,
}
fn row(line: &str, prefix: &str, t: u64) -> Option<Row> {
    let f: Vec<_> = line.split('\t').filter(|s| !s.is_empty()).collect();
    if f.len() < 15 {
        return None;
    }
    let (state, mut act, since) = match () {
        _ if f[2] == "1" => (Exited, "exited".into(), "-"),
        _ if f[5] != "-" => (Perm, "NEEDS PERMISSION".into(), f[5]),
        _ if f[9] != "-" => (Message, "message waiting".into(), f[9]),
        _ if f[11] != "1" => (Untracked, "-".into(), "-"),
        _ if f[3] == "idle" => (Idle, "idle".into(), "-"),
        _ if f[3] == "done" => (
            Done,
            if f[6] == "-" {
                "done".into()
            } else {
                format!("done · {}", f[6])
            },
            "-",
        ),
        _ if f[3] == "needs_you" => (Needs, "NEEDS YOU".into(), f[8]),
        _ => (
            Work,
            if f[6] == "-" { "starting" } else { f[6] }.into(),
            "-",
        ),
    };
    if f[14] != "-" {
        act.push_str(&format!(" · waiting on {}", f[14]))
    }
    let (project, name) = labels(&f, prefix);
    Some(Row {
        project,
        name,
        state,
        act,
        since: since.parse().unwrap_or(t),
    })
}
fn labels(f: &[&str], prefix: &str) -> (String, String) {
    let mut project = f[4];
    for key in [prefix, "projects-", "project-"] {
        project = project.strip_prefix(key).unwrap_or(project)
    }
    let project = if project.chars().count() > 10 {
        format!("{}…", project.chars().take(9).collect::<String>())
    } else {
        project.into()
    };
    let name = if f[1] == "-" { f[0] } else { f[1] };
    let len = name.chars().count();
    let name = if len > 18 {
        format!(
            "{}…{}",
            name.chars().take(7).collect::<String>(),
            name.chars().skip(len - 10).collect::<String>()
        )
    } else {
        name.into()
    };
    (project, name)
}
fn render(rows: &[Row], spin: &str, t: u64, blink: i64) -> String {
    let icons = ["⚠", "◆", "✉", spin, "○", "✓", "✗", "◦"];
    let mut projects: Vec<(&str, [usize; 8])> = vec![];
    let mut urgent = vec![];
    for r in rows {
        let i = r.state as usize;
        if i < 3 {
            urgent.push(r)
        }
        let j = projects
            .iter()
            .position(|p| p.0 == r.project)
            .unwrap_or_else(|| {
                projects.push((&r.project, [0; 8]));
                projects.len() - 1
            });
        projects[j].1[i] += 1;
    }
    let k = (t / 4) as usize;
    let r = if urgent.is_empty() {
        &rows[k % rows.len()]
    } else {
        urgent[k % urgent.len()]
    };
    let focus = focus(r, &icons, t, blink);
    let mut segments = vec![];
    for (pj, counts) in projects {
        let mut s = format!("#[fg=colour250]{pj}#[default]");
        for (i, n) in counts[..7].iter().enumerate() {
            if *n == 0 {
                continue;
            }
            let pad = if i < 3 { " " } else { "" };
            s.push_str(&format!(
                " #[{}]{pad}{} {n}{pad}#[default]",
                STYLES[i], icons[i]
            ));
        }
        segments.push(s);
    }
    format!(
        "#[align=centre]{focus}  #[fg=colour240]│#[default]  {}",
        segments.join(" #[fg=colour240]·#[default] ")
    )
}
fn pane_rows() -> Result<String> {
    let mut panes = ta_tmux::cmd::command()
        .args(["list-panes", "-a", "-F", PANES])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| Error::Fail)?;
    let input = panes.stdout.take().ok_or(Error::Fail)?;
    let data = module::capture(
        module::command("render")
            .env("LIST_CHIP", "1")
            .env("LC_ALL", "C")
            .stdin(input),
    );
    if !panes.wait().is_ok_and(|s| s.success()) {
        return Err(Error::Fail);
    }
    data
}

pub(super) fn chip(
    spin: Option<&str>,
    settings: &mut ta_core::settings::Settings<impl FnMut() -> Vec<u8>>,
) -> Result<String> {
    let prefix = format!(
        "{}-",
        options::get(
            settings,
            "TMUX_AGENTS_PREFIX",
            "@tmux_agents_session_prefix",
            "agents"
        )
        .to_string_lossy()
    );
    let blink = options::get(
        settings,
        "TMUX_AGENTS_BLINK_SECS",
        "@tmux_agents_blink_secs",
        "60",
    )
    .to_string_lossy()
    .parse()
    .unwrap_or(0);
    let t = now();
    let custom = env::var("CHIP_SPIN").unwrap_or_default();
    let spin = spin.unwrap_or_else(|| {
        if custom.is_empty() {
            FRAMES[(t % 10) as usize]
        } else {
            &custom
        }
    });
    let data = pane_rows()?;
    let rows: Vec<_> = data.lines().filter_map(|l| row(l, &prefix, t)).collect();
    if rows.is_empty() {
        if tm(&["show-options", "-gv", "status"]).is_ok_and(|s| s == "2") {
            tm(&[
                "run-shell",
                "-b",
                &format!("{} --chip-layout off", line("tmux-agents")),
            ])?;
        }
        return Ok(String::new());
    }
    Ok(render(&rows, spin, t, blink))
}
pub(super) fn status() -> Result<()> {
    const STATUS:&str="#{pane_id} #{?@parent,1,0} #{pane_dead} #{window_bell_flag} #{?#{==:#{@state},done},1,0} #{?@member,#{@member},0}";
    let data = tm(&["list-panes", "-a", "-F", STATUS]);
    let mut seen = std::collections::HashSet::new();
    let (mut n, mut b, mut d) = (0, 0, 0);
    for line in data.as_deref().unwrap_or_default().lines() {
        let f: Vec<_> = line.split_whitespace().collect();
        if f.len() < 6 || f[1] != "1" || f[5] == "1" || !seen.insert(f[0]) {
            continue;
        }
        if f[2] == "1" || f[4] == "1" {
            d += 1
        } else {
            n += 1;
            if f[3] == "1" {
                b += 1
            }
        }
    }
    print!("active subagents: {n}");
    if b > 0 {
        print!(" · {b} needs you")
    }
    if d > 0 {
        print!(" · {d} done")
    }
    data.map(drop)
}
const PANES:&str="#{pane_id}\t#{?@agent,#{@agent},-}\t#{pane_dead}\t#{?@state,#{@state},-}\t#{session_name}\t#{?@perm_since,#{@perm_since},-}\t#{?@activity,#{@activity},-}\t#{?@parent,#{@parent},-}\t#{?@attention_since,#{@attention_since},-}\t#{?@msg_waiting_since,#{@msg_waiting_since},-}\t#{?@member,#{@member},0}\t#{?@tracked,#{@tracked},0}\t#{?@shell,#{@shell},0}\t#{?@codex_startup_wait,1,0}";

fn focus(r: &Row, icons: &[&str], t: u64, blink: i64) -> String {
    let i = r.state as usize;
    let text = format!("{} {}: {}", icons[i], r.name, r.act);
    if i < 3 {
        let flash = if i128::from(t) - i128::from(r.since) >= i128::from(blink) {
            ",blink"
        } else {
            ""
        };
        format!("#[{}{flash}] {text} #[default]", STYLES[i])
    } else {
        let color = if r.state == Idle { 244 } else { 252 };
        format!("#[fg=colour{color}]{text}#[default]")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn focus_rotates_only_between_urgent_rows() {
        let make = |name, wait| {
            row(&format!("%1\t{name}\t0\tworking\tagents-projects-abcdefghijk\t-\treading\t%0\t-\t{wait}\t0\t1\t0\t0\tchild"),"agents-",100).unwrap()
        };
        let rows = [
            make("worker", "-"),
            make("first", "20"),
            make("second", "80"),
        ];
        let a = render(&rows, "SPIN", 100, 60);
        assert!(a.contains("✉ second: message waiting · waiting on child"));
        assert!(!a.contains(",blink"));
        assert!(a.contains("abcdefghi…#[default]"));
        assert!(a.contains("✉ 2 "));
        assert!(a.contains("SPIN 1"));
        let b = render(&rows, "SPIN", 104, 60);
        assert!(b.contains(",blink] ✉ first:"));
    }
}
