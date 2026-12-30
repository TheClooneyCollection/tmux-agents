//! Live chain scope and publish (M151 T97e2): `chain_profile_snapshot`,
//! `chain_profile_read_records`, `_chain_profile_scope`,
//! `chain_profile_find_root`, `chain_profile_lookup` and
//! `chain_profile_publish` of `bin/tmux-agents-chain-profile.sh`.
//! Errors print what the Perl bodies print and return `Err(())`.
mod publish;
use crate::adapters::sessions_dir;
pub use publish::publish;
use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    fs,
    io::{self, Write},
    os::unix::ffi::OsStrExt,
    process::{Command, Stdio},
};
use ta_core::{
    config::active::{self, Active},
    ids::valid_agent_id,
    json::{self, Style, Value},
};

type Bytes = Vec<u8>;
/// Live records by agent ID, as `chain_profile_records` carries them.
pub type Records = HashMap<Bytes, HashMap<Bytes, Bytes>>;

const PANES: &str = "#{pane_id}\t#{@agent}\t#{@role}\t#{@parent}\t#{pane_current_command}\t\
#{@state}\t#{@state_since}\t#{@perm_since}\t#{@msg_waiting_since}\t#{pane_dead}\t#{@tracked}\t\
#{@shell}\t#{@peers}\t#{@agent_id}";
const HEADER: &[u8] = b"members (launch arguments):\n\
PANE\tNAME\tROLE\tAGENT\tLAUNCH ARGS\tLAUNCH PROFILE\tLAUNCH REVISION\n";
const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn valid(id: &[u8]) -> bool {
    std::str::from_utf8(id).is_ok_and(valid_agent_id)
}

/// Perl's `$!` text, without Rust's `(os error N)` suffix.
fn strerror(e: &io::Error) -> String {
    let text = e.to_string();
    text.rfind(" (os error ")
        .map_or(text.clone(), |i| text[..i].to_owned())
}

fn fail<T>(msg: &[u8]) -> Result<T, ()> {
    let _ = io::stderr().write_all(&[b"chain profile: ", msg, b"\n"].concat());
    Err(())
}

/// Pane lines split like `split /\t/,$_,-1`, padded to the fourteen fields.
fn rows(panes: &[u8]) -> impl Iterator<Item = Vec<Bytes>> + '_ {
    let lines = panes.split(|b| *b == b'\n').filter(|l| !l.is_empty());
    lines.map(|l| {
        let mut row: Vec<Bytes> = l.split(|b| *b == b'\t').map(<[u8]>::to_vec).collect();
        if row.len() < 14 {
            row.resize(14, Bytes::new());
        }
        row
    })
}

/// One record file as the `id\tkey\tvalue` lines that `split /\t/,$_,3`
/// reads back: a tab in a key moves the rest of the key into the value.
fn record(data: &[u8]) -> HashMap<Bytes, Bytes> {
    let mut fields = HashMap::new();
    for line in data.split(|b| *b == b'\n') {
        let Some(eq) = line.iter().position(|b| *b == b'=') else {
            continue;
        };
        let joined = [&line[..eq], b"\t", &line[eq + 1..]].concat();
        let tab = joined.iter().position(|b| *b == b'\t').unwrap_or(0);
        fields.insert(joined[..tab].to_vec(), joined[tab + 1..].to_vec());
    }
    fields
}

/// `chain_profile_read_records`: only live identities, each read once.
pub fn read_records(panes: &[u8]) -> Result<Records, ()> {
    let dir = sessions_dir();
    let mut records = Records::new();
    let mut seen = HashSet::new();
    for row in rows(panes) {
        let id = &row[13];
        if !valid(id) || !seen.insert(id.clone()) {
            continue;
        }
        let path = dir.join(OsStr::from_bytes(id));
        match fs::read(&path) {
            Ok(data) => {
                records.insert(id.clone(), record(&data));
            }
            // Perl opens a directory and reads no lines from it.
            Err(_) if path.is_dir() => {}
            Err(e) if path.exists() => {
                let id = String::from_utf8_lossy(id);
                eprintln!("cannot read chain record {id}: {}", strerror(&e));
                return Err(());
            }
            Err(_) => {}
        }
    }
    Ok(records)
}

/// `chain_profile_records` as text: one `id\tkey\tvalue` line per field.
pub fn records_text(records: &Records) -> Bytes {
    let mut out = Bytes::new();
    for (id, fields) in records {
        for (key, value) in fields {
            out.extend([&id[..], key, value].join(&b'\t'));
            out.push(b'\n');
        }
    }
    out
}

/// The scope's reader of that text: `split /\t/,$_,3`, last value wins.
pub fn parse_records(text: &[u8]) -> Records {
    let mut records = Records::new();
    for line in text.split(|b| *b == b'\n') {
        let mut f = line.splitn(3, |b| *b == b'\t');
        if let (Some(id), Some(key), Some(value)) = (f.next(), f.next(), f.next()) {
            let fields = records.entry(id.to_vec()).or_default();
            fields.insert(key.to_vec(), value.to_vec());
        }
    }
    records
}

/// `chain_profile_snapshot`: the pane list and its live records.
pub fn snapshot() -> Result<(Bytes, Records), ()> {
    let out = Command::new("tmux")
        .args(["list-panes", "-a", "-F", PANES])
        .stderr(Stdio::inherit())
        .output()
        .map_err(drop)?;
    if !out.status.success() {
        return Err(());
    }
    let records = read_records(&out.stdout)?;
    Ok((out.stdout, records))
}

/// The root a pane resolves to: its stable ID and `chain_active`.
pub struct Root {
    pub id: Bytes,
    pub blob: Bytes,
}

/// `_chain_profile_scope` over one snapshot.
pub struct Scope<'a> {
    panes: HashMap<Bytes, Vec<Bytes>>,
    order: Vec<Bytes>,
    ids: HashMap<Bytes, usize>,
    records: &'a Records,
}

impl<'a> Scope<'a> {
    pub fn new(panes: &[u8], records: &'a Records) -> Self {
        let mut scope = Self {
            panes: HashMap::new(),
            order: Vec::new(),
            ids: HashMap::new(),
            records,
        };
        for row in rows(panes) {
            if scope.panes.contains_key(&row[0]) {
                continue;
            }
            *scope.ids.entry(row[13].clone()).or_default() += 1;
            scope.order.push(row[0].clone());
            scope.panes.insert(row[0].clone(), row);
        }
        scope
    }

    fn get(&self, id: &[u8], key: &[u8]) -> &'a [u8] {
        let records: &'a Records = self.records;
        let value = records.get(id).and_then(|r| r.get(key));
        value.map_or(b"", Vec::as_slice)
    }

    /// A pane name alone never proves membership: every parent's stable ID
    /// must match the record, and recorded chain roots must agree.
    fn root(&self, owner: &[u8]) -> Option<(&[u8], &[u8])> {
        let (mut pane, mut seen, mut visited) = (owner, HashSet::new(), Vec::new());
        loop {
            let row = self.panes.get(pane).filter(|_| seen.insert(pane))?;
            let id = row[13].as_slice();
            let rec = |key: &[u8]| self.get(id, key);
            let live = !row[1].is_empty() && row[9] != b"1" && row[11] != b"1";
            if !live || !valid(id) || self.ids.get(id) != Some(&1) {
                return None;
            }
            let (aid, at) = (rec(b"agent_id"), rec(b"pane"));
            if (!aid.is_empty() && aid != id) || (!at.is_empty() && at != pane) {
                return None;
            }
            if !rec(b"closed").is_empty() {
                return None;
            }
            visited.push(id);
            if row[3].is_empty() {
                let agree = visited.iter().all(|v| {
                    let root = self.get(v, b"chain_root");
                    root.is_empty() || root == id
                });
                let main = row[2] == b"main" && rec(b"parent").is_empty();
                return (main && agree).then_some((id, row[0].as_slice()));
            }
            let parent = self.panes.get(&row[3])?;
            if rec(b"parent").is_empty() || rec(b"parent") != parent[13] {
                return None;
            }
            pane = &row[3];
        }
    }

    /// `chain_profile_find_root`.
    pub fn find_root(&self, owner: &[u8]) -> Option<Root> {
        let (id, _) = self.root(owner)?;
        Some(Root {
            id: id.to_vec(),
            blob: self.get(id, b"chain_active").to_vec(),
        })
    }

    /// Scope modes `members` (every pane of the owner's chain) and `actual`
    /// (the owner alone, chain or not).
    pub fn members(&self, actual: bool, owner: &[u8]) -> Bytes {
        let root = self.root(owner).map(|(id, _)| id);
        if root.is_none() && !(actual && self.panes.contains_key(owner)) {
            return Bytes::new();
        }
        let mut out = HEADER.to_vec();
        for member in &self.order {
            let keep = match actual {
                true => member == owner,
                false => self.root(member).map(|(id, _)| id) == root,
            };
            if keep {
                out.extend(self.member(&self.panes[member]));
            }
        }
        out
    }

    fn member(&self, row: &[Bytes]) -> Bytes {
        let rec = |key: &[u8]| self.get(&row[13], key);
        // Perl `||`: an empty value and "0" both read as unknown.
        let known = |v: &'a [u8]| -> &'a [u8] {
            match v {
                b"" | b"0" => b"unknown",
                v => v,
            }
        };
        let encoded = rec(b"cli_args");
        let args = match (encoded.is_empty(), rec(b"cli_args_known") == b"1") {
            (false, _) => launch_args(encoded).unwrap_or_else(|| b"unknown".to_vec()),
            (true, true) => b"-".to_vec(),
            (true, false) => b"unknown".to_vec(),
        };
        let role: &[u8] = if row[2].is_empty() || row[2] == b"0" {
            b"unknown"
        } else {
            &row[2]
        };
        let fields: [&[u8]; 7] = [
            &row[0],
            &row[1],
            role,
            known(rec(b"kind")),
            &args,
            known(rec(b"chain_launch_profile")),
            known(rec(b"chain_launch_revision")),
        ];
        let mut line = fields.join(&b'\t');
        line.push(b'\n');
        line
    }
}

/// `encode_base64(DATA, "")`.
pub fn base64(data: &[u8]) -> Bytes {
    let mut out = Bytes::new();
    for part in data.chunks(3) {
        let mut buf = [0; 4];
        buf[1..=part.len()].copy_from_slice(part);
        let n = u32::from_be_bytes(buf);
        for i in 0..4 {
            let digit = B64[((n >> (18 - i * 6)) & 63) as usize];
            out.push(if i > part.len() { b'=' } else { digit });
        }
    }
    out
}

/// `decode_base64` of text the strict pattern admits: whole bytes only.
fn unbase64(text: &[u8]) -> Option<Bytes> {
    let body = text.strip_suffix(b"==").or_else(|| text.strip_suffix(b"="));
    let body = body.unwrap_or(text);
    let (mut out, mut acc, mut bits) = (Bytes::new(), 0u32, 0);
    for c in body {
        let digit = B64.iter().position(|d| d == c)? as u32;
        acc = (acc << 6 | digit) & 0xffff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// A canonical base64 NUL-terminated argv as a JSON array; arguments that
/// are not UTF-8 read as Latin-1, as JSON::PP encodes byte strings.
fn launch_args(encoded: &[u8]) -> Option<Bytes> {
    let bytes = unbase64(encoded).filter(|b| base64(b) == encoded && b.ends_with(b"\0"))?;
    let mut argv: Vec<&[u8]> = bytes.split(|b| *b == 0).collect();
    argv.pop();
    let text = |a: &[u8]| match std::str::from_utf8(a) {
        Ok(s) => s.to_owned(),
        Err(_) => a.iter().map(|&b| char::from(b)).collect(),
    };
    let array = Value::Array(argv.into_iter().map(|a| Value::String(text(a))).collect());
    Some(json::dumps(&array, Style::Compact).into_bytes())
}

/// `chain_profile_lookup`: the root, and its decoded profile if it has one.
pub fn lookup(scope: &Scope, owner: &[u8]) -> Result<(Option<Root>, Option<Active>), ()> {
    let root = scope.find_root(owner);
    let blob = root.as_ref().map_or(&[][..], |r| &r.blob);
    if blob.is_empty() {
        return Ok((root, None));
    }
    match active::decode(blob) {
        Ok(picked) => Ok((root, Some(picked))),
        Err(msg) => fail(&msg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &[u8] = b"a000000000001";
    const B: &[u8] = b"a000000000002";

    fn pane(id: &str, name: &str, role: &str, parent: &str, aid: &[u8]) -> String {
        let aid = String::from_utf8_lossy(aid);
        format!("{id}\t{name}\t{role}\t{parent}\tx\t\t\t\t\t0\t1\t\t\t{aid}\n")
    }

    fn records(rows: &[(&[u8], &[u8])]) -> Records {
        let rows = rows.iter().map(|(id, data)| (id.to_vec(), record(data)));
        rows.collect()
    }

    #[test]
    fn root_walks_matching_parents_only() {
        let panes = pane("%1", "m", "main", "", A) + &pane("%2", "w", "worker", "%1", B);
        let main = b"agent_id=a000000000001\nchain_active=Zm9v".as_slice();
        let r = records(&[(A, main), (B, b"parent=a000000000001")]);
        let root = Scope::new(panes.as_bytes(), &r).find_root(b"%2").unwrap();
        assert_eq!((&root.id[..], &root.blob[..]), (A, &b"Zm9v"[..]));
        let r = records(&[(B, b"parent=a000000000009")]);
        assert!(Scope::new(panes.as_bytes(), &r).find_root(b"%2").is_none());
        let r = records(&[(B, b"parent=a000000000001\nchain_root=a000000000003")]);
        assert!(Scope::new(panes.as_bytes(), &r).find_root(b"%2").is_none());
        let twice = panes.clone() + &pane("%3", "x", "main", "", A);
        let none = Records::new();
        assert!(Scope::new(twice.as_bytes(), &none)
            .find_root(b"%1")
            .is_none());
    }

    #[test]
    fn members_print_launch_arguments() {
        let panes = pane("%1", "m", "main", "", A) + &pane("%2", "w", "0", "%1", B);
        let args = String::from_utf8(base64(b"--x\0\xff\0")).unwrap();
        let b =
            format!("parent=a000000000001\nkind=codex\ncli_args={args}\nchain_launch_profile=p");
        let r = records(&[(A, b"cli_args_known=1"), (B, b.as_bytes())]);
        let scope = Scope::new(panes.as_bytes(), &r);
        let out = String::from_utf8(scope.members(false, b"%2")).unwrap();
        let rows: Vec<_> = out.lines().skip(2).collect();
        assert_eq!(rows[0], "%1\tm\tmain\tunknown\t-\tunknown\tunknown");
        assert_eq!(
            rows[1],
            "%2\tw\tunknown\tcodex\t[\"--x\",\"\u{ff}\"]\tp\tunknown"
        );
        let actual = String::from_utf8(scope.members(true, b"%2")).unwrap();
        assert_eq!(actual.lines().count(), 3);
        assert!(Scope::new(b"", &r).members(true, b"%9").is_empty());
    }

    #[test]
    fn launch_args_need_canonical_base64() {
        assert_eq!(launch_args(b"AA=="), Some(b"[\"\"]".to_vec()));
        assert_eq!(launch_args(b"AA"), None);
        assert_eq!(launch_args(b"QQ=="), None);
        let fields = record(b"k\tx=v\nnoeq\n=e");
        assert_eq!(fields[&b"k"[..]], b"x\tv");
        assert_eq!(fields[&b""[..]], b"e");
        assert_eq!(fields.len(), 2);
    }
}
