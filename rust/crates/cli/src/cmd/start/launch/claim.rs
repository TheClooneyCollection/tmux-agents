//! Lines 374 to 555: claim the current pane's identity and name, write the
//! launch record, then hand over to the agent.
use super::super::plan::{self, Agent};
use super::host::{self, panes, text, Lib};
use super::inner::{self, Inner};
use super::shell::{argv, die, is_tty, tty, Ctx, Res};
use super::{agent, record};
use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use ta_core::{launch::full_agent_kind, names};
use ta_store::paths::Paths;
use ta_tmux::{cmd::Tmux, panes::Panes};

/// The pane and the identity this launch owns once allocated.
pub struct Claim {
    pub pane: OsString,
    pub agent_id: OsString,
}

fn os(s: &str) -> &OsStr {
    OsStr::new(s)
}

fn display(cx: &Ctx, pane: &OsStr, format: &str, quiet: bool) -> Res<OsString> {
    cx.must(&argv("display-message -p -t", &[pane, os(format)]), quiet)
}

/// `pane_agent_id` inside a test: a failure reads as empty.
pub fn agent_id(cx: &Ctx, pane: &OsStr) -> OsString {
    cx.tmux(
        &argv("display-message -p -t", &[pane, os("#{@agent_id}")]),
        true,
    )
    .1
}

/// Lines 381 to 397: a wrapper's pinned ID may be claimed only from its own idle terminal.
fn wrapper(cx: &Ctx, pane: &OsStr) -> Res<OsString> {
    let id = display(cx, pane, "#{@agent_id}", true)?;
    if id.is_empty() {
        return Ok(id);
    }
    let pin = cx
        .tmux(
            &argv("show -pqv -t", &[pane, os("@codex_wrapper_id")]),
            false,
        )
        .1;
    let pane_tty = cx
        .tmux(&argv("display -p -t", &[pane, os("#{pane_tty}")]), false)
        .1;
    let own = is_tty(0) && tty() == pane_tty;
    let nested = ["CODEX_THREAD_ID", "CLAUDECODE", "TMUX_AGENTS_ID"]
        .iter()
        .any(|k| cx.nonempty(k));
    let detect = || host::detect(cx, pane);
    plan::check_wrapper(
        &pane.to_string_lossy(),
        id.as_bytes(),
        pin.as_bytes(),
        own,
        nested,
        detect,
    )
    .or_else(die)?;
    Ok(id)
}

/// `name_kind_for KIND` for a kind already known to be valid.
fn prefix(kind: &OsStr, homes: &OsStr) -> OsString {
    if kind != "claude" && kind != "codex" && full_agent_kind(kind, homes) {
        return "codex".into();
    }
    kind.to_owned()
}

/// Lines 374 to 404: the pane, its existing name and a wrapper's pinned ID.
fn locate(cx: &mut Ctx, inner: &mut Inner) -> Res<(OsString, OsString, OsString)> {
    if inner.current {
        let (pane, format) = inner::verify_terminal(cx)?;
        inner.format = format;
        return Ok((pane, OsString::new(), OsString::new()));
    }
    let pane = host::self_pane(cx)?;
    let existing = display(cx, &pane, "#{@agent}", true)?;
    let wrapper_id = if existing.is_empty() {
        wrapper(cx, &pane)?
    } else {
        OsString::new()
    };
    if !existing.is_empty() {
        let stdin_tty = tty();
        let pane_tty = display(cx, &pane, "#{pane_tty}", false)?;
        let own = is_tty(0) && plan::owns_terminal(stdin_tty.as_bytes(), pane_tty.as_bytes());
        plan::check_named(&existing.to_string_lossy(), own).or_else(die)?;
    }
    Ok((pane, existing, wrapper_id))
}

fn given_name(cx: &Ctx, prefix: &OsStr, agent: &Agent) -> Res<OsString> {
    let format = (!agent.exact).then(|| {
        let tmux = Tmux::from_env().ok();
        let mut settings = ta_tmux::options::settings(tmux.as_ref());
        settings
            .get(
                cx.var("TMUX_AGENTS_NAME_FORMAT").as_deref(),
                "@tmux_agents_name_format",
                "prefixed",
            )
            .to_string_lossy()
            .into_owned()
    });
    names::format_given_name(
        &text(prefix),
        &text(&cx.dir),
        &text(&cx.var("HOME").unwrap_or_default()),
        &text(&agent.name),
        agent.exact,
        format.as_deref(),
    )
    .map(OsString::from)
    .or_else(|e| die(e.to_string()))
}

/// Lines 374 to 460, then the rest with `finish` on every exit.
pub fn launch(cx: &mut Ctx, mut agent: Agent, inner: &mut Inner) -> Res<()> {
    let (pane, mut existing, wrapper_id) = locate(cx, inner)?;
    cx.pane.clone_from(&pane);
    let prefix = prefix(&agent.kind, &cx.codex_homes);
    if !agent.name.is_empty() && agent.name != existing {
        agent.name = given_name(cx, &prefix, &agent)?;
        if !existing.is_empty() && agent.name != existing {
            host::rename(cx, &pane, &agent.name)?;
            existing = agent.name.clone();
        }
    }
    if !inner.current {
        host::migrate(cx)?;
    }
    cx.set("TMUX_AGENTS_DEPTH", Some(os("0")));
    cx.set("TMUX_AGENTS_KIND", Some(&agent.kind));
    let agent_id = if inner.attempt_id.is_empty() {
        let Some(id) = host::new_id(cx) else {
            return die(format!(
                "cannot allocate agent identity for pane {}",
                pane.to_string_lossy()
            ));
        };
        id
    } else {
        inner.attempt_id.clone()
    };
    if !existing.is_empty() {
        host::clear(cx, &pane, true)?;
    }
    let claim = Claim { pane, agent_id };
    let status = claimed(cx, &claim, agent, existing, &wrapper_id, &prefix, inner);
    let finished = agent::finish(cx, &claim, inner);
    match (status, finished) {
        (_, Err(code)) | (Err(code), _) => Err(code),
        (Ok(0), Ok(())) => Ok(()),
        (Ok(code), Ok(())) => Err(code),
    }
}

fn cannot_claim<T>(pane: &OsStr) -> Res<T> {
    die(format!(
        "cannot claim agent identity for pane {}; run start from a fresh pane",
        pane.to_string_lossy()
    ))
}

/// Lines 461 to 467: claim the clean pane in one server-side step.
fn take_current(cx: &Ctx, claim: &Claim, format: &str) -> Res<()> {
    let (pane, id) = (&claim.pane, &claim.agent_id);
    let guard = format!("#{{==:{format},}}");
    let mut action = OsString::from("set-option -p -t ");
    action.push(pane);
    action.push(" @agent_id ");
    action.push(id);
    cx.must(&argv("if-shell -F -t", &[pane, os(&guard), &action]), false)?;
    if agent_id(cx, pane) != *id {
        return die("pane was claimed during chain startup; use --new-window");
    }
    host::migrate(cx)
}

/// Lines 461 to 480: claim a clean pane or rotate a wrapper pin, then the identity.
fn take_identity(cx: &Ctx, claim: &Claim, wrapper_id: &OsStr, inner: &Inner) -> Res<()> {
    let (pane, id) = (&claim.pane, &claim.agent_id);
    if inner.current {
        take_current(cx, claim, &inner.format)?;
    } else if !wrapper_id.is_empty() {
        let mut filter = OsString::from("#{==:#{@agent_id},");
        filter.push(wrapper_id);
        filter.push("}");
        let owners = cx.must(&argv("list-panes -a -F #{pane_id} -f", &[&filter]), false)?;
        let record = Paths::from_env().sessions_dir().join(wrapper_id).exists();
        let (p, w, i) = (
            pane.to_string_lossy(),
            wrapper_id.to_string_lossy(),
            id.to_string_lossy(),
        );
        if let Some(guard) = plan::rotation_guard(&p, &w, &owners.to_string_lossy(), record) {
            let action = format!(
                "set-option -p -t {p} @agent_id {i} ; set-option -pu -t {p} @codex_wrapper_id"
            );
            cx.must(
                &argv("if-shell -F -t", &[pane, os(&guard), os(&action)]),
                false,
            )?;
        }
        if agent_id(cx, pane) != *id {
            return cannot_claim(pane);
        }
    }
    if !host::claim_id(cx, pane, id) {
        return cannot_claim(pane);
    }
    Ok(())
}

/// Lines 461 to 573: everything `finish` must follow. `Ok` is the exit status.
fn claimed(
    cx: &mut Ctx,
    claim: &Claim,
    mut agent: Agent,
    existing: OsString,
    wrapper_id: &OsStr,
    prefix: &OsStr,
    inner: &mut Inner,
) -> Res<u8> {
    take_identity(cx, claim, wrapper_id, inner)?;
    let name = match existing.is_empty() {
        false => existing,
        true => fresh_name(cx, &agent.name, prefix)?,
    };
    host::set_name(cx, &claim.pane, &name)?;
    if agent.kind == "claude" {
        for arg in agent.args.iter_mut().take(agent.template_count) {
            let text = arg.as_bytes();
            if let Some(expanded) = expand(text, name.as_bytes()) {
                *arg = OsStr::from_bytes(&expanded).to_owned();
            }
        }
    }
    if cx.var("TMUX_START_CHAIN_ROLE").is_some_and(|r| r == "main") {
        agent.role = "main";
    }
    if !agent.role.is_empty() {
        cx.must(
            &argv(
                "set-option -p -t",
                &[&claim.pane, os("@role"), os(agent.role)],
            ),
            false,
        )?;
    }
    cx.set("TMUX_START_CHAIN_ROLE", None);
    record::records(cx, claim, &agent, &name, inner)?;
    agent::start(cx, claim, &mut agent, inner)
}

/// `${arg//\{name\}/$name}`.
fn expand(text: &[u8], name: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut rest = text;
    let mut found = false;
    while let Some(at) = rest.windows(6).position(|w| w == b"{name}") {
        out.extend_from_slice(&rest[..at]);
        out.extend_from_slice(name);
        rest = &rest[at + 6..];
        found = true;
    }
    out.extend_from_slice(rest);
    found.then_some(out)
}

/// `unique_name GIVEN`, or `name_for PREFIX "$PWD"` without a given name.
fn fresh_name(cx: &Ctx, given: &OsStr, prefix: &OsStr) -> Res<OsString> {
    if Tmux::from_env().is_err() {
        return match given.is_empty() {
            false => cx.lib_line(r#"unique_name "$1""#, &[given]),
            true => cx.lib_line(r#"name_for "$1" "$2""#, &[prefix, &cx.dir]),
        };
    }
    if !given.is_empty() {
        let given = text(given);
        let unique =
            |p: &mut Panes<Lib>| Ok(names::unique_name(&given, |n| !p.find_pane(n).is_empty()));
        return panes(cx, unique).unwrap_or(Err(1)).map(OsString::from);
    }
    let format = OsStr::new("#{@agent}");
    let live = cx.tmux(&argv("list-panes -a -F", &[format]), false).1;
    let taken: Vec<Cow<str>> = live
        .as_bytes()
        .split(|&b| b == b'\n')
        .map(String::from_utf8_lossy)
        .collect();
    let home = cx.var("HOME").unwrap_or_default();
    let name = names::name_for(&text(prefix), &text(&cx.dir), &text(&home), &taken);
    Ok(name.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_expand_every_name_placeholder() {
        assert_eq!(
            expand(b"--name={name}/{name}", b"m"),
            Some(b"--name=m/m".to_vec())
        );
        assert_eq!(expand(b"--model", b"m"), None);
    }

    #[test]
    fn profiles_name_themselves_codex() {
        let homes = OsStr::new("extra=/tmp/profile");
        assert_eq!(prefix(OsStr::new("extra"), homes), "codex");
        assert_eq!(prefix(OsStr::new("claude"), homes), "claude");
        assert_eq!(prefix(OsStr::new("aider"), homes), "aider");
    }
}
