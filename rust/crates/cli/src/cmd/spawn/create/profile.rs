//! Which agent to start and with what: the owner's chain profile, a role's
//! row, the inherited agent and the plain-spawn warning.
//! `bin/tmux-spawn` lines 726 to 812.

use super::super::parse::{
    inherited_agent, legacy_role_homes, plain_warning, select_role, Args, Legacy, RoleRow,
};
use super::caller::{record, Caller, P};
use super::shell::{clear_chain_env, Shell};
use super::{die, known, Fail};
use std::env;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use ta_core::codex_homes::profile_for_home;
use ta_core::launch::full_agent_kind;
use ta_core::roles::{role_env, ROLES};
use ta_tmux::spawn::show;

/// The resolved launch: agent, its arguments and accounts, and the chain
/// facts recorded for it.
pub struct Choice {
    pub agent: OsString,
    pub homes: OsString,
    pub source: String,
    pub root: String,
    pub legacy_root: String,
    /// The active profile's name and revision, when one applies.
    pub profile: Option<(OsString, OsString)>,
}

/// `chain_profile_lookup OWNER`, and the caller's own root for a `--for`
/// spawn without an active profile, then every role row it decoded.
const LOOKUP: &str = r#"chain_profile_lookup "$1" || die 'could not resolve owner chain profile'
blob="$chain_profile_blob" root="$chain_profile_root" caller_root=""
if [ -n "$3" ] && [ -z "$blob" ]; then
  chain_profile_find_root "$2" || die 'could not resolve caller chain root'
  caller_root="$chain_profile_root"
fi
printf '%s\0' "$root" "$blob" "$chain_profile_name" "$chain_profile_revision" "$chain_profile_codex_homes" "$caller_root"
for r in "${CHAIN_ROLES[@]}"; do
  v="chain_$r" a="chain_${r}_args" s="chain_${r}_source"
  printf '%s\0' "${!v:-}" "${!a:-}" "${!s:-}"
done"#;

/// `resolve_legacy_owner_role ROLE`: the role's row under the owner's
/// accounts when `$2` is 1, else under the current mapping.
const ROLE: &str = r#"resolve_role() {
  local TMUX_AGENTS_CODEX_HOMES="${TMUX_AGENTS_CODEX_HOMES:-}"
  if [ "$2" = 1 ]; then TMUX_AGENTS_CODEX_HOMES="$3"; fi
  chain_roles_resolve "$1"
}
resolve_role "$@"
v="chain_$1" a="chain_${1}_args" s="chain_${1}_source"
printf '%s\0' "${!v:-}" "${!a:-}" "${!s:-}" "$codex_homes""#;

struct Lookup {
    root: String,
    blob: Vec<u8>,
    name: OsString,
    revision: OsString,
    caller_root: String,
    rows: Vec<RoleRow>,
}

fn os(bytes: &[u8]) -> OsString {
    OsString::from_vec(bytes.to_vec())
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn lookup(sh: &Shell, c: &Caller, for_spawn: bool) -> Result<Lookup, Fail> {
    let flag: &OsStr = if for_spawn { "1".as_ref() } else { "".as_ref() };
    let args: [&OsStr; 3] = [c.owner.as_ref(), c.pane.as_ref(), flag];
    let out = sh.raw(LOOKUP, &args)?;
    let f: Vec<&[u8]> = out.split(|&b| b == 0).collect();
    let field = |i: usize| f.get(i).copied().unwrap_or_default();
    let rows = (0..ROLES.len()).map(|i| RoleRow {
        agent: os(field(6 + 3 * i)),
        args: os(field(7 + 3 * i)),
        source: text(field(8 + 3 * i)),
        homes: os(field(4)),
    });
    Ok(Lookup {
        root: text(field(0)),
        blob: field(1).to_vec(),
        name: os(field(2)),
        revision: os(field(3)),
        caller_root: text(field(5)),
        rows: rows.collect(),
    })
}

fn snapshot(root: &str) -> Result<Option<Legacy>, Fail> {
    let encoded = record(root, "chain_legacy")?;
    match encoded.is_empty() {
        true => Ok(None),
        false => Legacy::decode(encoded.as_bytes()).map(Some).or_else(die),
    }
}

/// The chain state after ownership: a cross-chain `--for` without a
/// profile drops the caller's overrides for the receiver's legacy snapshot;
/// an active profile exports its rows.
struct Chain {
    look: Lookup,
    legacy_root: String,
    owner_accounts: Option<OsString>,
}

fn chain(p: &P, sh: &Shell, c: &Caller, a: &Args) -> Result<Chain, Fail> {
    let look = lookup(sh, c, !a.for_name.is_empty())?;
    let mut ch = Chain {
        look,
        legacy_root: String::new(),
        owner_accounts: None,
    };
    let l = &ch.look;
    if l.blob.is_empty() && !l.root.is_empty() {
        let inherited = record(&p.pane_agent_id(&c.pane), "chain_legacy_inherited")?;
        if inherited == l.root {
            ch.legacy_root = inherited;
        }
    }
    if !a.for_name.is_empty() && l.blob.is_empty() && l.caller_root != l.root {
        clear_chain_env();
        ch.owner_accounts = Some(OsString::new());
        if !l.root.is_empty() {
            if let Some(legacy) = snapshot(&l.root)? {
                for (key, value) in legacy.env() {
                    env::set_var(key, value);
                }
                ch.owner_accounts = Some(legacy.accounts);
                ch.legacy_root = l.root.clone();
            }
        }
    }
    if !ch.look.blob.is_empty() {
        for (role, row) in ROLES.iter().zip(&ch.look.rows) {
            let key = role_env(role);
            env::set_var(format!("{key}_ARGS"), &row.args);
            env::set_var(key, &row.agent);
        }
    }
    Ok(ch)
}

/// A role's row without an active profile, under the owner's accounts
/// when the legacy snapshot or a cross-chain owner says so.
fn legacy_row(sh: &Shell, ch: &Chain, role: &str) -> Result<RoleRow, Fail> {
    let snap = match ch.legacy_root.is_empty() || ch.owner_accounts.is_some() {
        true => None,
        false => snapshot(&ch.legacy_root)?,
    };
    let owner = ch.owner_accounts.as_deref();
    let homes = legacy_role_homes(role, owner, snap.as_ref(), |k: &str| env::var_os(k));
    let set: &OsStr = if homes.is_some() {
        "1".as_ref()
    } else {
        "".as_ref()
    };
    let homes = homes.unwrap_or_default();
    let out = sh.raw(ROLE, &[role.as_ref(), set, &homes])?;
    let f: Vec<&[u8]> = out.split(|&b| b == 0).collect();
    let field = |i: usize| f.get(i).copied().unwrap_or_default();
    Ok(RoleRow {
        agent: os(field(0)),
        args: os(field(1)),
        source: text(field(2)),
        homes: os(field(3)),
    })
}

/// `--role`: the row's agent, args, name and accounts, unless overridden.
fn role(sh: &Shell, ch: &Chain, a: &mut Args) -> Result<(OsString, String), Fail> {
    let role = super::lossy(&a.role).into_owned();
    let row = match ch.look.blob.is_empty() {
        true => legacy_row(sh, ch, &role)?,
        false => {
            let i = ROLES.iter().position(|r| *r == role).unwrap_or(0);
            ch.look.rows[i].clone()
        }
    };
    let full = |agent: &OsStr, homes: &OsStr| full_agent_kind(agent, homes);
    let sel = select_role(a, &row, &sh.homes, full, known).or_else(die)?;
    if let Some(warning) = &sel.warning {
        eprintln!("{warning}");
    }
    a.agent = sel.agent;
    a.agent_args = sel.agent_args;
    a.name = sel.name;
    Ok((sel.homes, sel.source))
}

/// The caller's own agent when none was named, resolved from its record.
fn inherit(p: &P, sh: &Shell, pane: &str) -> Result<OsString, Fail> {
    let id = p.pane_agent_id(pane);
    let recorded = match ta_core::ids::valid_agent_id(&id) {
        true => record(&id, "kind")?,
        false => String::new(),
    };
    let homes = sh.homes.clone();
    let profile = |home: &OsStr| profile_for_home(&homes, home).map(OsStr::to_owned);
    let command = || {
        sh.call(r#"pane_command "$1""#, &[pane.as_ref()])
            .ok()
            .map(OsString::from)
    };
    let known = |agent: &OsStr| known(agent, &homes);
    inherited_agent(
        recorded.into(),
        |k: &str| env::var_os(k),
        profile,
        command,
        known,
    )
    .or_else(die)
}

/// The agent, accounts and chain facts for this spawn, in bash order.
pub fn choose(p: &P, sh: &Shell, c: &Caller, a: &mut Args) -> Result<Choice, Fail> {
    let explicit = !a.agent.is_empty();
    let ch = chain(p, sh, c, a)?;
    let (mut homes, mut source) = (sh.homes.clone(), "inherited".to_string());
    if explicit {
        source = "positional".into();
    }
    if !a.role.is_empty() {
        (homes, source) = role(sh, &ch, a)?;
    }
    let agent = match a.agent.is_empty() {
        true => inherit(p, sh, &c.pane)?,
        false => a.agent.clone(),
    };
    let pane_role = show(p.tmux, &c.pane, "@role");
    if let Some(warning) = plain_warning(
        a,
        &agent,
        OsStr::from_bytes(pane_role.as_bytes()),
        |k: &str| env::var_os(k),
    ) {
        eprintln!("{warning}");
    }
    a.agent = agent;
    let profile =
        (!ch.look.blob.is_empty()).then(|| (ch.look.name.clone(), ch.look.revision.clone()));
    Ok(Choice {
        agent: a.agent.clone(),
        homes,
        source,
        root: ch.look.root.clone(),
        legacy_root: ch.legacy_root.clone(),
        profile,
    })
}
