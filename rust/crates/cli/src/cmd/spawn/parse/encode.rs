//! Agent argument encoding, command quoting and the legacy chain snapshot.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use ta_core::base64;
use ta_core::roles::{role_env, ENV_ROLES};

/// `encode_agent_args`: base64 of each argument followed by NUL; no
/// arguments encode as empty.
pub fn encode_agent_args(args: &[OsString]) -> String {
    let mut data = Vec::new();
    for arg in args {
        data.extend_from_slice(arg.as_bytes());
        data.push(0);
    }
    String::from_utf8(base64::encode(&data)).unwrap_or_default()
}

/// `decode_agent_args`: Perl's lenient base64, then every NUL-terminated
/// argument; bytes after the last NUL are dropped, as `read -d ''` does.
pub fn decode_agent_args(encoded: &[u8]) -> Vec<OsString> {
    let digits: Vec<u8> = encoded
        .iter()
        .take_while(|&&c| c != b'=')
        .filter(|c| base64::ALPHABET.contains(c))
        .copied()
        .collect();
    let bytes = base64::decode(&digits).unwrap_or_default();
    let mut args: Vec<OsString> = bytes
        .split(|&b| b == 0)
        .map(|s| OsString::from_vec(s.to_vec()))
        .collect();
    args.pop();
    args
}

/// `quote_command`: each word as ` '...'`, a quote as `'\''`.
pub fn quote_command(words: &[&OsStr]) -> OsString {
    let mut out = Vec::new();
    for word in words {
        out.push(b' ');
        out.extend(ta_core::text::quoted(word.as_bytes()));
    }
    OsString::from_vec(out)
}

/// A root's `chain_legacy` record: `v1`, its accounts map, then agent and
/// args for each of `CHAIN_ENV_ROLES`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Legacy {
    pub accounts: OsString,
    pub roles: Vec<(OsString, OsString)>,
}

impl Legacy {
    pub fn decode(encoded: &[u8]) -> Result<Self, String> {
        let args = decode_agent_args(encoded);
        if args.len() != 16 || args[0] != "v1" {
            return Err("invalid legacy chain launch snapshot".into());
        }
        let roles = args[2..].chunks(2).map(|p| (p[0].clone(), p[1].clone()));
        Ok(Self {
            accounts: args[1].clone(),
            roles: roles.collect(),
        })
    }

    /// The snapshot as a named chain profile's TSV rows, for S8b's migrate
    /// of `chain_legacy`. The accounts stay with the record, as the
    /// `chain_launch_codex_homes` a profile launch writes.
    pub fn profile_rows(&self) -> Vec<u8> {
        let roles = ta_core::config::profiles::ROLES.iter().zip(&self.roles);
        roles
            .flat_map(|(role, (agent, args))| {
                [
                    role,
                    &b"\t"[..],
                    agent.as_bytes(),
                    b"\t",
                    args.as_bytes(),
                    b"\n",
                ]
                .concat()
            })
            .collect()
    }

    /// The profile name the migrate gives a root's snapshot.
    pub fn profile_name(root: &str) -> String {
        format!("legacy-{root}")
    }

    /// `restore_legacy_chain_snapshot`'s exports, in `CHAIN_ENV_ROLES` order.
    pub fn env(&self) -> Vec<(String, OsString)> {
        let pairs = ENV_ROLES.iter().zip(&self.roles);
        pairs
            .flat_map(|(role, (agent, args))| {
                let key = format!("TMUX_AGENTS_CHAIN_{role}");
                [(format!("{key}_ARGS"), args.clone()), (key, agent.clone())]
            })
            .collect()
    }
}

/// `resolve_legacy_owner_role`'s accounts: `Some` replaces
/// `TMUX_AGENTS_CODEX_HOMES` for the role lookup, `None` keeps it. `owner`
/// is the receiving chain's accounts when resolving for another chain.
pub fn legacy_role_homes(
    role: &str,
    owner: Option<&OsStr>,
    snapshot: Option<&Legacy>,
    env: impl Fn(&str) -> Option<OsString>,
) -> Option<OsString> {
    if let Some(owner) = owner {
        return Some(owner.into());
    }
    let key = role_env(role);
    let live = env(&key).filter(|v| !v.is_empty())?;
    let index = ENV_ROLES
        .iter()
        .position(|r| key.ends_with(&format!("_{r}")))?;
    let snapshot = snapshot?;
    (snapshot.roles[index].0 == live).then(|| snapshot.accounts.clone())
}
