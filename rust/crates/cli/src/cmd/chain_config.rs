use super::chain_profile::{helper, known, trusted};
use crate::units::Outcome;
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Write},
    os::unix::ffi::{OsStrExt, OsStringExt},
    process::ExitCode,
};
use ta_core::{config::chain, kv, roles, settings::Settings};
use ta_store::paths::Paths;
use ta_tmux::{cmd::Tmux, options};

const HELP:&str="usage: tmux-agents chain-config [ROLE] [--from NAME] [--main AGENT] [--interface AGENT] [--worker AGENT] [--args] [--sources]
       tmux-agents chain-config set ROLE AGENT [-- ARGS]
Set args are space-separated without quoting; whitespace inside an argument is rejected.
Roles: main designer interface worker reviewer runner researcher (secondary aliases interface).
TSV role/agent, optionally args then source; one role without flags prints its agent.
Outside tmux (TMUX unset), only environment/defaults apply; an inaccessible TMUX is an error.
In a named chain, shows future role settings; otherwise shows legacy defaults.";

fn quote(value: &[u8]) -> Vec<u8> {
    let mut out = vec![b'\''];
    for &byte in value {
        if byte == b'\'' {
            out.extend(b"'\\''")
        } else {
            out.push(byte)
        }
    }
    out.push(b'\'');
    out
}

fn set(fields: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    let role = std::str::from_utf8(&fields[1]).unwrap();
    let agent = OsStr::from_bytes(&fields[2]);
    // A setter can also address the default server from outside a pane.
    let tmux = Tmux::from_env().ok();
    if let Some(t) = &tmux {
        t.require_tmux()?
    } else {
        helper("chain-config", "require_tmux", &[])?;
    }
    let mut settings = options::settings(tmux.as_ref());
    let homes = options::codex_homes(tmux.as_ref(), &mut settings);
    if !known(agent, &homes) {
        return Err(format!("unknown {role} '{}'", agent.to_string_lossy()));
    }
    let mut out = vec![];
    for (suffix, value) in [("", &fields[2]), ("_args", &fields[3])] {
        let key = format!("@tmux_agents_chain_{role}{suffix}");
        let value = OsStr::from_bytes(value);
        let ok = if let Some(t) = &tmux {
            t.command()
                .args(["set-option", "-g", &key])
                .arg(value)
                .status()
                .is_ok_and(|s| s.success())
        } else {
            helper(
                "chain-config",
                r#"tmux set-option -g "$1" "$2""#,
                &[OsStr::new(&key), value],
            )?;
            true
        };
        if !ok {
            return Err(String::new());
        }
        out.extend(format!("set -g {key} ").bytes());
        out.extend(quote(value.as_bytes()));
        out.push(b'\n');
    }
    Ok(out)
}

fn preferences(id: &str) -> Result<Vec<roles::EnvChange>, String> {
    let data = fs::read(Paths::from_env().sessions_dir().join(id)).unwrap_or_default();
    let fields = kv::fields(&data);
    let get = |key: &[u8]| {
        fields
            .iter()
            .find(|(k, _)| *k == key)
            .and_then(|(_, v)| std::str::from_utf8(v).ok())
            .unwrap_or("")
    };
    Ok(roles::codex_preferences(get(b"codex_preferences"), get(b"kind"))?.unwrap_or_default())
}

fn legacy(
    fields: &[Vec<u8>],
    overrides: &roles::Overrides,
    tmux: Option<&Tmux>,
    id: Option<&str>,
) -> Result<Vec<u8>, String> {
    let changes = id.map(preferences).transpose()?.unwrap_or_default();
    let read = |key: &str| match changes.iter().find(|(k, _)| k == key) {
        Some((_, v)) => v.as_ref().map(OsString::from),
        None => env::var_os(key),
    };
    let mut settings =
        Settings::new(|| tmux.map_or_else(Vec::new, |t| options::show_options(Some(t))));
    let homes = options::codex_homes(tmux, &mut settings);
    let role = std::str::from_utf8(&fields[1]).unwrap();
    let rows = roles::resolve(&[role], overrides, read, &mut settings, |a| {
        known(a, &homes)
    })?;
    roles::print(&rows, role, fields[3] == b"1", fields[4] == b"1")
}

const PANES:&str="#{pane_id}\t#{@agent}\t#{@role}\t#{@parent}\t#{pane_current_command}\t#{@state}\t#{@state_since}\t#{@perm_since}\t#{@msg_waiting_since}\t#{pane_dead}\t#{@tracked}\t#{@shell}\t#{@peers}\t#{@agent_id}";

pub(super) struct Snapshot {
    panes: Vec<Vec<Vec<u8>>>,
    records: std::collections::HashMap<Vec<u8>, Vec<u8>>,
}

impl Snapshot {
    pub(super) fn read(t: &Tmux) -> Result<Self, String> {
        let raw = t
            .checked(&["list-panes", "-a", "-F", PANES])
            .map_err(|e| e.to_string())?;
        let dir = Paths::from_env().sessions_dir();
        let mut records = std::collections::HashMap::new();
        let mut panes = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for line in kv::lines_of(&raw) {
            let mut row: Vec<_> = line.split(|c| *c == b'\t').map(<[u8]>::to_vec).collect();
            row.resize(14, vec![]);
            let id = &row[13];
            if !records.contains_key(id) {
                if let Ok(key) = std::str::from_utf8(id) {
                    if ta_core::ids::valid_agent_id(key) {
                        let path = dir.join(key);
                        let data = match fs::read(&path) {
                            Ok(data) => data,
                            Err(e) if path.exists() => {
                                return Err(format!("cannot read chain record {key}: {e}"))
                            }
                            Err(_) => vec![],
                        };
                        records.insert(id.clone(), data);
                    }
                }
            }
            if seen.insert(row[0].clone()) {
                panes.push(row)
            }
        }
        Ok(Self { panes, records })
    }

    fn field(&self, id: &[u8], key: &[u8]) -> &[u8] {
        self.records
            .get(id)
            .and_then(|data| kv::fields(data).into_iter().find(|(k, _)| *k == key))
            .map_or(b"", |(_, v)| v)
    }

    fn pane(&self, pane: &[u8]) -> Option<&[Vec<u8>]> {
        self.panes.iter().find(|r| r[0] == pane).map(Vec::as_slice)
    }

    // A pane name alone never proves membership. Match every live parent
    // against the saved stable ID and any recorded chain root.
    pub(super) fn root(&self, owner: &[u8]) -> Option<&[u8]> {
        let mut row = self.pane(owner)?;
        let mut visited = Vec::new();
        loop {
            let id = row[13].as_slice();
            let get = |key: &[u8]| self.field(id, key);
            if row[1].is_empty()
                || row[9] == b"1"
                || row[11] == b"1"
                || !self.records.contains_key(id)
                || self.panes.iter().filter(|r| r[13] == id).count() != 1
                || visited.contains(&id)
                || (!get(b"agent_id").is_empty() && get(b"agent_id") != id)
                || (!get(b"pane").is_empty() && get(b"pane") != row[0])
                || !get(b"closed").is_empty()
            {
                return None;
            }
            visited.push(id);
            let parent = get(b"parent");
            if row[3].is_empty() {
                return (row[2] == b"main"
                    && parent.is_empty()
                    && visited.iter().all(|p| {
                        let root = self.field(p, b"chain_root");
                        root.is_empty() || root == id
                    }))
                .then_some(id);
            }
            row = self.pane(&row[3])?;
            if parent.is_empty() || parent != row[13] {
                return None;
            }
        }
    }
}

fn named(t: &Tmux, fields: &[Vec<u8>], overrides: &roles::Overrides) -> Result<Vec<u8>, String> {
    let snapshot = Snapshot::read(t)?;
    let mine = env::var_os("TMUX_PANE").unwrap_or_default();
    let caller = if fields[2].is_empty() {
        mine.as_bytes()
    } else {
        &fields[2]
    };
    let owner = snapshot.panes.iter().find(|r| {
        (r[0] == caller || r[1] == caller) && !r[1].is_empty() && r[9] != b"1" && r[11] != b"1"
    });
    let Some(row) = owner else {
        if fields[2].is_empty() {
            return Ok(vec![]);
        }
        return Err("caller is not a live named agent".into());
    };
    if trusted(t).is_some() && row[0] != mine.as_bytes() {
        return Err("trusted callers may only query their own chain".into());
    }
    let Some(id) = snapshot.root(&row[0]) else {
        return Ok(vec![]);
    };
    let blob = snapshot.field(id, b"chain_active");
    if blob.is_empty() {
        return Ok(vec![]);
    }
    profile_rows(blob, fields, overrides)
}

fn profile_rows(
    blob: &[u8],
    fields: &[Vec<u8>],
    overrides: &roles::Overrides,
) -> Result<Vec<u8>, String> {
    let fail = |msg: Vec<u8>| {
        let _ = io::stderr().write_all(&[b"chain profile: ", msg.as_slice(), b"\n"].concat());
        String::new()
    };
    let mut active = ta_core::config::active::decode(blob).map_err(fail)?;
    let bytes = |v: &OsString| v.as_bytes().to_vec();
    let values = roles::ROLES.map(|r| overrides.get(r).map(bytes).unwrap_or_default());
    let homes = OsString::from_vec(std::mem::take(&mut active.codex_homes));
    active
        .apply_overrides(
            &values,
            |a| known(OsStr::from_bytes(a), &homes),
            |msg| {
                let _ = io::stderr().write_all(msg);
            },
        )
        .map_err(fail)?;
    let role = std::str::from_utf8(&fields[1]).unwrap();
    let role = if role.is_empty() {
        role
    } else {
        roles::canon(role)?
    };
    let (sources, args) = (fields[3] == b"1", fields[4] == b"1");
    Ok(super::status::profile_table(&active, role, sources, args))
}
fn query(fields: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    let tmux = Tmux::from_env().ok();
    if let Some(t) = &tmux {
        t.require_tmux()?
    }
    let args: Vec<_> = fields[5..]
        .iter()
        .cloned()
        .map(OsString::from_vec)
        .collect();
    let overrides = roles::parse_options(&args)?;
    let id = tmux.as_ref().and_then(trusted);
    if !fields[2].is_empty() || id.is_some() {
        let Some(t) = tmux.as_ref() else {
            return Err("--from requires a live tmux server".into());
        };
        let out = named(t, fields, &overrides)?;
        if !out.is_empty() {
            return Ok(out);
        }
    }
    legacy(fields, &overrides, tmux.as_ref(), id.as_deref())
}

pub fn run(args: &[OsString]) -> Outcome {
    let args: Vec<_> = args.iter().map(|s| s.as_bytes().to_vec()).collect();
    let fields = match chain::parse(b"chain-config", &args) {
        Ok(f) => f,
        Err(msg) => {
            let _ = io::stderr()
                .write_all(&[b"tmux-agents-chain-config: ", msg.as_slice(), b"\n"].concat());
            return Some(ExitCode::FAILURE);
        }
    };
    let result = match fields[0].as_slice() {
        b"help" => {
            println!("{HELP}");
            return Some(ExitCode::SUCCESS);
        }
        b"set" => set(&fields),
        _ => query(&fields),
    };
    Some(match result {
        Ok(data) if io::stdout().write_all(&data).is_ok() => ExitCode::SUCCESS,
        Err(msg) if !msg.is_empty() => {
            eprintln!("tmux-agents-chain-config: {msg}");
            ExitCode::FAILURE
        }
        _ => ExitCode::FAILURE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ta_core::config::active::Active;

    #[test]
    fn frozen_role_keeps_arguments_only_for_the_same_agent() {
        let rows = roles::ROLES.map(|_| (b"codex".to_vec(), b"--model x".to_vec()));
        let active = Active::from_rows(b"team", rows, b"")
            .freeze([1; 16])
            .unwrap();
        let query = |args: &[&str], overrides: &roles::Overrides| {
            let args = args
                .iter()
                .map(|v| v.as_bytes().to_vec())
                .collect::<Vec<_>>();
            let fields = chain::parse(b"chain-config", &args).unwrap();
            profile_rows(&active.blob, &fields, overrides).unwrap()
        };
        assert_eq!(query(&["worker"], &roles::Overrides::new()), b"codex\n");
        let detail = ["worker", "--args", "--sources"];
        assert_eq!(
            query(&detail, &roles::Overrides::new()),
            b"worker\tcodex\t--model x\tprofile:team\n"
        );
        let mut overrides = roles::Overrides::from([("worker", "codex".into())]);
        assert_eq!(
            query(&detail, &overrides),
            b"worker\tcodex\t--model x\texplicit\n"
        );
        overrides.insert("worker", "claude".into());
        assert_eq!(query(&detail, &overrides), b"worker\tclaude\t-\texplicit\n");
    }
}
