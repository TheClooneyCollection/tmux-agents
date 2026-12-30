use super::peers::{wrapper, Adapter};
use crate::units::Outcome;
mod overview;
pub(super) use overview::profile_table;
use overview::{overview, profile, profile_records, tail};
use std::{collections::HashSet, env, ffi::OsString, process::ExitCode};
use ta_core::roles;
use ta_tmux::{
    cmd::Tmux,
    panes::{Env, Error, Panes, Result},
};
const HOST: Adapter = Adapter("tmux-agents-status");
const FORMAT:&str="#{pane_id}\t#{@agent}\t#{@role}\t#{@parent}\t#{pane_current_command}\t#{@state}\t#{@state_since}\t#{@perm_since}\t#{@msg_waiting_since}\t#{pane_dead}\t#{@tracked}\t#{@shell}\t#{@peers}\t#{@agent_id}\t#{pane_current_path}\t#{session_name}:#{window_index}.#{pane_index}\t#{@activity}\t#{@launch_hooks}";
#[derive(Default)]
struct Options<'a> {
    from: &'a str,
    peer: &'a str,
    notes: bool,
    handoff: bool,
    full: bool,
}
fn die(s: &str) -> Outcome {
    HOST.finish(Err(Error::Die(s.into())))
}
pub fn run(args: &[OsString]) -> Outcome {
    let mut o = Options::default();
    let mut args = args.iter();
    while let Some(a) = args.next() {
        match a.to_str()? {
            "--from" => match args.next().and_then(|s| s.to_str()) {
                Some(s) if !s.is_empty() => o.from = s,
                _ => return die("--from needs a name"),
            },
            "--missions" => {
                if args.next().is_some_and(|s| s == "full") {
                    o.full = true
                } else {
                    return die("--missions accepts full");
                }
            }
            "--notes" => o.notes = true,
            "--handoff" => o.handoff = true,
            "-h" | "--help" => {
                println!("usage: tmux-agents status [--from ME] [--notes] [--handoff] [--missions full] [PEER]");
                return Some(ExitCode::SUCCESS);
            }
            s if s.starts_with('-') => return die(&format!("unknown option: {s}")),
            _ if !o.peer.is_empty() => return die("expected one PEER"),
            s => o.peer = s,
        }
    }
    if wrapper() {
        return screen(&o, None);
    }
    let tmux = Tmux::from_env_or_plain();
    match local(&tmux, &o) {
        Ok(Some(p)) => screen(&o, Some(p)),
        res => HOST.finish(res.map(|_| ())),
    }
}
pub(super) fn unit(name: &str) -> std::process::Command {
    let mut cmd = std::process::Command::new(env::current_exe().expect("resolve tmux-agents-rs"));
    cmd.arg(name)
        .env_remove("TMUX_AGENTS_RUST_SCRIPT")
        .env("TMUX_AGENTS_RUST_DIR", crate::fallback::bin_dir());
    cmd
}
pub(super) fn wrapped(name: &str) -> bool {
    matches!(
        super::peers::native::core(&["wrapped", "", name]),
        Some(Ok(_))
    )
}
fn screen(o: &Options, p: Option<String>) -> Outcome {
    let mut cmd = unit("mcp");
    if let Some(p) = p {
        cmd.env("TMUX_PANE", p);
    }
    Some(ExitCode::from(
        cmd.args(["--screen", "status", o.from, o.peer, "5"])
            .status()
            .ok()
            .and_then(|s| s.code())
            .unwrap_or(1) as u8,
    ))
}
type Row<'a> = [&'a str; 18];
fn local(t: &Tmux, o: &Options) -> Result<Option<String>> {
    if o.from.is_empty() {
        Panes::new(t, HOST, Env::from_env(HOST.0, "")).require_trusted_pane("")?
    }
    t.require_tmux().map_err(Error::Die)?;
    let raw = t
        .checked(&["list-panes", "-a", "-F", FORMAT])
        .map_err(tmux_error)?;
    let snapshot = String::from_utf8_lossy(&raw);
    let rows = unique_rows(&snapshot);
    let records = profile_records(&snapshot)?;
    let pane = env::var("TMUX_PANE").unwrap_or_default();
    let caller = default(o.from, &pane);
    let me = rows
        .iter()
        .find(|r| r[0] == caller || r[1] == caller)
        .ok_or_else(|| Error::Die("caller is not a live named agent; pass --from ME".into()))?;
    if me[1].is_empty() {
        return Err(Error::Die(
            "this pane has no name; run tmux-peers first".into(),
        ));
    }
    let peer = o.peer;
    let target = if peer.is_empty() {
        me
    } else {
        let Some(p) = rows.iter().find(|r| r[1] == peer && live(r)) else {
            if wrapped(peer) {
                return Ok(Some(me[0].into()));
            }
            return Err(Error::Die(format!("no live agent named '{peer}'")));
        };
        if p[0] != me[0] && !me[12].split(' ').any(|id| id == p[0]) {
            return Err(Error::Die(format!("not connected to '{peer}'")));
        }
        p
    };
    render(&rows, target, !peer.is_empty(), &records);
    profile(&snapshot, &records, me, target, !peer.is_empty())?;
    if !peer.is_empty() {
        let out = t
            .checked(&["capture-pane", "-p", "-t", target[0]])
            .map_err(tmux_error)?;
        tail(&out, 5);
    } else {
        overview(me, o)?
    }
    Ok(None)
}
fn default<'a>(s: &'a str, d: &'a str) -> &'a str {
    if s.is_empty() {
        d
    } else {
        s
    }
}
fn live(r: &Row) -> bool {
    r[9] != "1" && r[11] != "1"
}
fn state<'a>(r: &Row<'a>) -> &'a str {
    match () {
        _ if r[9] == "1" => "exited",
        _ if !r[7].is_empty() => "permission",
        _ if !r[8].is_empty() => "message waiting",
        _ if r[11] == "1" => "shell",
        _ if r[10] != "1" => "-",
        _ if r[5] == "needs_you" => "needs you",
        _ => default(r[5], "working"),
    }
}
fn since<'a>(r: &Row<'a>) -> &'a str {
    default(r[7], default(r[8], default(r[6], "-")))
}
fn ancestors<'a>(rows: &'a [Row<'a>], r: &'a Row<'a>) -> impl Iterator<Item = &'a Row<'a>> {
    let mut seen = HashSet::from([r[0]]);
    std::iter::successors(Some(r), move |p| {
        rows.iter().find(|a| a[0] == p[3] && seen.insert(a[0]))
    })
    .skip(1)
}
fn render(rows: &[Row], p: &Row, peer: bool, records: &str) {
    let role = roles::canon(default(p[2], p[1].rsplit('-').next().unwrap())).unwrap_or("none");
    let kind = records
        .lines()
        .rev()
        .find_map(|s| {
            let mut f = s.split('\t');
            (f.next() == Some(p[13]) && f.next() == Some("kind")).then(|| f.next().unwrap_or(""))
        })
        .unwrap_or_else(|| match p[1].split('-').next() {
            Some(k @ ("claude" | "codex")) => k,
            _ => p[4],
        });
    let waiting: Vec<_> = rows
        .iter()
        .filter(|r| {
            live(r)
                && r[10] == "1"
                && r[5] == "working"
                && ancestors(rows, r)
                    .take_while(|a| live(a) && a[5] != "working")
                    .any(|a| a[0] == p[0])
        })
        .map(|r| r[1])
        .collect();
    print!(
        "{}: {} ({}) role={role} parent={} depth={} kind={kind} state={} since={}",
        if peer { "peer" } else { "you" },
        p[1],
        p[0],
        default(p[3], "-"),
        ancestors(rows, p).count(),
        state(p),
        since(p)
    );
    if !waiting.is_empty() {
        print!(" waiting on {}", waiting.join(", "))
    }
    println!();
    details(rows, p, peer)
}
fn details(rows: &[Row], p: &Row, peer: bool) {
    if peer {
        if !p[16].is_empty() {
            println!("activity: {}", p[16])
        }
        return;
    }
    if p[3].is_empty() && p[2].is_empty() {
        println!(
            "no role claimed; run: tmux-agents role main --from {}",
            p[1]
        )
    }
    for (i, r) in p[12]
        .split_ascii_whitespace()
        .filter_map(|id| rows.iter().find(|r| r[0] == id && live(r)))
        .enumerate()
    {
        if i == 0 {
            println!("peers:\nNAME\tPANE\tCOMMAND\tWHERE\tSTATE\tSINCE\tWAITING ON")
        }
        println!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}",
            r[1],
            r[0],
            r[4],
            r[15],
            state(r),
            since(r),
            default(r[8], "-")
        )
    }
}
fn unique_rows(snapshot: &str) -> Vec<Row<'_>> {
    let mut seen = HashSet::new();
    snapshot
        .lines()
        .map(|s| {
            let mut fields = s.split('\t');
            std::array::from_fn(|_| fields.next().unwrap_or(""))
        })
        .filter(|r| seen.insert(r[0]))
        .collect()
}
fn tmux_error(e: std::io::Error) -> Error {
    eprint!("{e}");
    Error::Fail
}
