//! Lines 499 to 528: the launch record, then either the frozen profile's
//! chain root and publication or a main's complete legacy role snapshot.
use super::super::plan::Agent;
use super::claim::Claim;
use super::inner::{Frozen, Inner};
use super::shell::{Ctx, Res};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;

const LEGACY: &str = r#"id=$1; shift
record_set "$id" chain_legacy "$(/usr/bin/perl -MMIME::Base64=encode_base64 -e \
  'print encode_base64(join("\0", @ARGV) . "\0", "")' -- "$@")""#;

const FROZEN: &str = r#". "$here/tmux-agents-chain-profile.sh"
id=$1 blob=$2
record_set "$id" chain_root "$id"
record_set "$id" chain_launch_profile "$3"
record_set "$id" chain_launch_revision "$4"
record_set "$id" chain_launch_codex_homes "$5"
shift 5
record_set "$id" cli_args "$(/usr/bin/perl -MMIME::Base64=encode_base64 -e \
  'print encode_base64(join("\0", @ARGV) . "\0", "") if @ARGV' -- "$@")"
record_set "$id" cli_args_known 1
chain_profile_publish "$id" "$blob" || die 'could not publish chain profile'"#;

pub fn records(cx: &Ctx, claim: &Claim, agent: &Agent, name: &OsStr, inner: &Inner) -> Res<()> {
    let id = &claim.agent_id;
    set(id, "name", name)?;
    set(id, "kind", &agent.kind)?;
    set(id, "dir", &cx.dir)?;
    set(id, "launcher", OsStr::new("1"))?;
    set(id, "depth", OsStr::new("0"))?;
    if let Some(frozen) = &inner.frozen {
        return publish(cx, claim, agent, frozen);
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
fn publish(cx: &Ctx, claim: &Claim, agent: &Agent, frozen: &Frozen) -> Res<()> {
    let mut args: Vec<&OsStr> = vec![
        &claim.agent_id,
        &frozen.blob,
        &frozen.name,
        &frozen.revision,
        &cx.codex_homes,
    ];
    args.extend(agent.args.iter().map(OsString::as_os_str));
    cx.call(FROZEN, &args)
}

/// `record_set ID KEY VALUE` under `set -e`.
pub fn set(id: &OsStr, key: &str, value: &OsStr) -> Res<()> {
    let id = id.to_str().unwrap_or("");
    crate::adapters::record_set(id, key.as_bytes(), value.as_bytes())
}
