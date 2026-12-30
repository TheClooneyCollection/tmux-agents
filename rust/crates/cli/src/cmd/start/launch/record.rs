//! Lines 499 to 528: the launch record, then either the frozen profile's
//! chain root and publication or a main's complete legacy role snapshot.
use super::super::plan::Agent;
use super::claim::Claim;
use super::inner::{Frozen, Inner};
use super::shell::{die, Ctx, Res};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;

const LEGACY: &str = r#"id=$1; shift
record_set "$id" chain_legacy "$(/usr/bin/perl -MMIME::Base64=encode_base64 -e \
  'print encode_base64(join("\0", @ARGV) . "\0", "")' -- "$@")""#;

pub fn records(cx: &Ctx, claim: &Claim, agent: &Agent, name: &OsStr, inner: &Inner) -> Res<()> {
    let id = &claim.agent_id;
    set(id, "name", name)?;
    set(id, "kind", &agent.kind)?;
    set(id, "dir", &cx.dir)?;
    set(id, "launcher", OsStr::new("1"))?;
    set(id, "depth", OsStr::new("0"))?;
    if let Some(frozen) = &inner.frozen {
        return publish(claim, agent, frozen, &cx.codex_homes);
    }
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

/// Lines 504 to 512: the root's launch profile, its argv and the publication.
fn publish(claim: &Claim, agent: &Agent, frozen: &Frozen, homes: &OsStr) -> Res<()> {
    let id = claim.agent_id.to_string_lossy();
    let set = |key: &str, value: &[u8]| crate::adapters::record_set(&id, key.as_bytes(), value);
    set("chain_root", claim.agent_id.as_bytes())?;
    set("chain_launch_profile", frozen.name.as_bytes())?;
    set("chain_launch_revision", frozen.revision.as_bytes())?;
    set("chain_launch_codex_homes", homes.as_bytes())?;
    let argv: Vec<u8> = agent
        .args
        .iter()
        .flat_map(|a| [a.as_bytes(), b"\0"].concat())
        .collect();
    set("cli_args", &crate::cmd::chain_profile::base64(&argv))?;
    set("cli_args_known", b"1")?;
    let blob = frozen.blob.as_bytes();
    crate::cmd::chain_profile::publish(claim.agent_id.as_bytes(), blob, b"")
        .or_else(|()| die("could not publish chain profile"))
}

/// `record_set ID KEY VALUE` under `set -e`.
pub fn set(id: &OsStr, key: &str, value: &OsStr) -> Res<()> {
    let id = id.to_str().unwrap_or("");
    crate::adapters::record_set(id, key.as_bytes(), value.as_bytes())
}
