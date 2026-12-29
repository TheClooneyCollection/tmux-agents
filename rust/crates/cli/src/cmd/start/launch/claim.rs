//! Lines 374 to 555 without a chain: claim the current pane's identity and
//! name, write the launch record, then hand over to the agent.
use super::super::plan::{self, Agent};
use super::agent;
use super::shell::{argv, die, is_tty, tty, Ctx, Res};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use ta_core::launch::full_agent_kind;
use ta_store::paths::Paths;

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
    let detect = || match cx.lib(r#"pane_agent_command "$1" --detect >/dev/null"#, &[pane]) {
        Ok(_) => 0,
        Err(code) => i32::from(code),
    };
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

/// Lines 374 to 460, then the rest with `finish` on every exit.
pub fn launch(cx: &mut Ctx, mut agent: Agent) -> Res<()> {
    let pane = cx.lib_line("self_pane locator", &[])?;
    let mut existing = display(cx, &pane, "#{@agent}", true)?;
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
    let prefix = prefix(&agent.kind, &cx.codex_homes);
    if !agent.name.is_empty() && agent.name != existing {
        let exact = os(if agent.exact { "1" } else { "0" });
        let body = r#"format_given_name "$1" "$2" "$3" "$4""#;
        agent.name = cx.lib_line(body, &[&prefix, &cx.dir, &agent.name, exact])?;
        if !existing.is_empty() && agent.name != existing {
            cx.call(r#"rename_agent "$1" "$2""#, &[&pane, &agent.name])?;
            existing = agent.name.clone();
        }
    }
    cx.call("ensure_agent_ids; migrate_turn_state", &[])?;
    cx.set("TMUX_AGENTS_DEPTH", Some(os("0")));
    cx.set("TMUX_AGENTS_KIND", Some(&agent.kind));
    let Ok(agent_id) = cx.lib_line("new_agent_id", &[]) else {
        return die(format!(
            "cannot allocate agent identity for pane {}",
            pane.to_string_lossy()
        ));
    };
    if !existing.is_empty() {
        cx.call(r#"clear_agent "$1" 1"#, &[&pane])?;
    }
    let claim = Claim { pane, agent_id };
    let status = claimed(cx, &claim, agent, existing, &wrapper_id, &prefix);
    let finished = agent::finish(cx, &claim);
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

/// Lines 468 to 480: rotate a wrapper pin, then claim the new identity.
fn take_identity(cx: &Ctx, claim: &Claim, wrapper_id: &OsStr) -> Res<()> {
    let (pane, id) = (&claim.pane, &claim.agent_id);
    if !wrapper_id.is_empty() {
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
    if cx
        .lib(r#"ensure_agent_id "$1" "$2" >/dev/null"#, &[pane, id])
        .is_err()
    {
        return cannot_claim(pane);
    }
    Ok(())
}

/// Lines 468 to 573: everything `finish` must follow. `Ok` is the exit status.
fn claimed(
    cx: &mut Ctx,
    claim: &Claim,
    mut agent: Agent,
    existing: OsString,
    wrapper_id: &OsStr,
    prefix: &OsStr,
) -> Res<u8> {
    take_identity(cx, claim, wrapper_id)?;
    let name = if !existing.is_empty() {
        existing
    } else if !agent.name.is_empty() {
        cx.lib_line(r#"unique_name "$1""#, &[&agent.name])?
    } else {
        cx.lib_line(r#"name_for "$1" "$2""#, &[prefix, &cx.dir])?
    };
    cx.call(r#"set_name "$1" "$2""#, &[&claim.pane, &name])?;
    if agent.kind == "claude" {
        for arg in agent.args.iter_mut().take(agent.template_count) {
            let text = arg.as_bytes();
            if let Some(expanded) = expand(text, name.as_bytes()) {
                *arg = OsStr::from_bytes(&expanded).to_owned();
            }
        }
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
    records(cx, claim, &agent, &name)?;
    agent::start(cx, claim, &agent)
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

const RECORD: &str = r#"record_set "$1" name "$2"
record_set "$1" kind "$3"
record_set "$1" dir "$4"
record_set "$1" launcher 1
record_set "$1" depth 0"#;

const LEGACY: &str = r#"id=$1; shift
record_set "$id" chain_legacy "$(/usr/bin/perl -MMIME::Base64=encode_base64 -e \
  'print encode_base64(join("\0", @ARGV) . "\0", "")' -- "$@")""#;

/// Lines 499 to 528: the record, and a main's complete legacy role snapshot.
fn records(cx: &Ctx, claim: &Claim, agent: &Agent, name: &OsStr) -> Res<()> {
    cx.call(RECORD, &[&claim.agent_id, name, &agent.kind, &cx.dir])?;
    if agent.role != "main" {
        return Ok(());
    }
    let mut snapshot: Vec<OsString> = vec!["v1".into(), cx.codex_homes.clone()];
    for key in ta_core::launch::launch_env_names()
        .iter()
        .filter(|k| k.starts_with("TMUX_AGENTS_CHAIN_"))
    {
        match cx.var(key) {
            Some(value) => snapshot.push(value),
            None => return Ok(()),
        }
    }
    let mut args: Vec<&OsStr> = vec![&claim.agent_id];
    args.extend(snapshot.iter().map(OsString::as_os_str));
    cx.call(LEGACY, &args)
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
