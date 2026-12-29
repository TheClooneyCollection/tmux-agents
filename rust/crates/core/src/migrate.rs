//! One-time state migrations from `bin/lib.sh`: the pure halves of
//! `_migrate_agent_ids_locked` (its embedded Perl) and
//! `_migrate_turn_state_locked`.
//!
//! Nothing here reads files or runs tmux. `ta_store::identity` takes the
//! snapshot, reads the records, holds the locks and writes the results.
//! Values are bytes, as Perl sees them. The journal stores each byte as one
//! JSON character, which is what `encode_json` does with Perl byte strings,
//! so a journal written by either side replays on the other.

use crate::kv::lines_of;
use std::collections::{BTreeMap, BTreeSet};
use std::io;

pub type Bytes = Vec<u8>;
pub type Names = BTreeMap<Bytes, Bytes>;
pub type Fields = BTreeMap<Bytes, Bytes>;

/// The `list-panes -a -F` format of the identity snapshot.
pub const ID_FORMAT: &str = "#{pane_id}\t#{@agent}\t#{@agent_id}\t#{@closed}\t#{@shell}";

/// Perl `/^a[0-9a-f]{12}$/`.
pub fn is_id(value: &[u8]) -> bool {
    value.len() == 13
        && value[0] == b'a'
        && value[1..]
            .iter()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pane {
    pub name: Bytes,
    pub id: Bytes,
    pub closed: Bytes,
}

/// Snapshot rows keyed by pane id, shell panes left out.
pub fn parse_panes(out: &[u8]) -> BTreeMap<Bytes, Pane> {
    let mut panes = BTreeMap::new();
    for line in lines_of(out) {
        let field: Vec<&[u8]> = line.split(|&b| b == b'\t').collect();
        let at = |i: usize| field.get(i).map_or(Bytes::new(), |f| f.to_vec());
        if at(4) == b"1" {
            continue;
        }
        let (name, id, closed) = (at(1), at(2), at(3));
        panes.insert(at(0), Pane { name, id, closed });
    }
    panes
}

/// IDs a fresh ID must avoid: live pane IDs and every record filename.
pub fn used_ids(panes: &BTreeMap<Bytes, Pane>, files: &[(Bytes, Bytes)]) -> BTreeSet<Bytes> {
    let ids = panes
        .values()
        .map(|p| p.id.clone())
        .filter(|id| !id.is_empty());
    ids.chain(files.iter().map(|f| f.0.clone())).collect()
}

fn key_of(line: &[u8]) -> Option<&[u8]> {
    let i = line.iter().position(|&b| b == b'=')?;
    (i > 0).then(|| &line[..i])
}

/// Perl `fields`: `^([^=]+)=(.*)$` per line, the last value wins.
pub fn fields(text: &[u8]) -> Fields {
    let mut values = Fields::new();
    for line in text.split(|&b| b == b'\n') {
        if let Some(key) = key_of(line) {
            values.insert(key.to_vec(), line[key.len() + 1..].to_vec());
        }
    }
    values
}

/// Perl `replace_fields`: drop lines whose key is replaced, then append the
/// non-empty replacements in key order. `split /\n/` drops trailing empty
/// lines, and the result always ends with one newline.
pub fn replace_fields(text: &[u8], values: &Fields) -> Bytes {
    let mut lines: Vec<&[u8]> = text.split(|&b| b == b'\n').collect();
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.retain(|l| !key_of(l).is_some_and(|k| values.contains_key(k)));
    let mut out: Vec<Bytes> = lines.into_iter().map(<[u8]>::to_vec).collect();
    for (key, value) in values.iter().filter(|(_, v)| !v.is_empty()) {
        out.push([key.as_slice(), b"=", value].concat());
    }
    let mut text = out.join(&b'\n');
    text.push(b'\n');
    text
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    pub old: Bytes,
    pub id: Bytes,
    pub text: Bytes,
}

/// The journal: name to ID, legacy records to convert, pane options.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub names: Names,
    pub records: Vec<Record>,
    pub panes: BTreeMap<Bytes, Pane>,
}

type Random<'a> = &'a mut dyn FnMut() -> io::Result<String>;

fn fresh_id(used: &mut BTreeSet<Bytes>, random: Random) -> io::Result<Bytes> {
    loop {
        let id = format!("a{}", random()?).into_bytes();
        if used.insert(id.clone()) {
            return Ok(id);
        }
    }
}

fn new_format(file: &[u8], values: &Fields) -> bool {
    is_id(file)
        && values
            .get(b"agent_id".as_slice())
            .is_some_and(|v| v == file)
}

fn known_or_fresh(
    names: &Names,
    key: &[u8],
    used: &mut BTreeSet<Bytes>,
    random: Random,
) -> io::Result<Bytes> {
    match names.get(key) {
        Some(id) => Ok(id.clone()),
        None => fresh_id(used, random),
    }
}

/// Build the journal from the snapshot and the record files (sorted
/// filename and contents). `random` gives twelve hex digits per call.
pub fn plan(
    panes: &BTreeMap<Bytes, Pane>,
    files: &[(Bytes, Bytes)],
    used: &mut BTreeSet<Bytes>,
    random: Random,
) -> io::Result<Plan> {
    let mut plan = Plan::default();
    // Existing new-format records recover mappings even if an old record
    // was already deleted by an interrupted conversion.
    for (file, text) in files {
        let values = fields(text);
        let name = values.get(b"name".as_slice()).filter(|n| !n.is_empty());
        if let (true, Some(name)) = (new_format(file, &values), name) {
            plan.names.insert(name.clone(), file.clone());
        }
    }
    for (pane, v) in panes.iter().filter(|(_, v)| !v.name.is_empty()) {
        let id = match is_id(&v.id) {
            true => v.id.clone(),
            false => known_or_fresh(&plan.names, &v.name, used, random)?,
        };
        plan.names.insert(v.name.clone(), id.clone());
        plan.panes.insert(pane.clone(), Pane { id, ..v.clone() });
    }
    for (file, text) in files.iter().filter(|(f, t)| !new_format(f, &fields(t))) {
        let id = known_or_fresh(&plan.names, file, used, random)?;
        plan.names.insert(file.clone(), id.clone());
        let (old, text) = (file.clone(), text.clone());
        plan.records.push(Record { old, id, text });
    }
    // Also capture unnamed panes' options, which may reference named agents.
    for (pane, v) in panes {
        plan.panes.entry(pane.clone()).or_insert_with(|| v.clone());
    }
    Ok(plan)
}

/// The converted record: `agent_id`, `name` and the parent pair.
pub fn record_text(record: &Record, names: &Names) -> Bytes {
    let mut updates = Fields::from([
        (b"agent_id".to_vec(), record.id.clone()),
        (b"name".to_vec(), record.old.clone()),
    ]);
    let parent = fields(&record.text).remove(b"parent".as_slice());
    if let Some(parent) = parent.filter(|p| !p.is_empty()) {
        let id = names.get(&parent).cloned().unwrap_or_default();
        updates.insert(b"parent".to_vec(), id);
        updates.insert(b"parent_name".to_vec(), parent);
    }
    replace_fields(&record.text, &updates)
}

/// Perl `\s` on bytes.
fn space(b: &u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'\x0b' | b'\x0c')
}

/// The new `@closed`: names mapped to IDs, known ID-shaped values kept,
/// the rest dropped, each ID once.
pub fn closed_ids(closed: &[u8], names: &Names, used: &BTreeSet<Bytes>) -> Bytes {
    let mut ids: Vec<&[u8]> = Vec::new();
    for name in closed.split(space).filter(|n| !n.is_empty()) {
        let id = match names.get(name) {
            Some(id) => id.as_slice(),
            None if is_id(name) && used.contains(name) => name,
            None => continue,
        };
        if !id.is_empty() && !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids.join(&b' ')
}

/// Queue metadata with `from_id` and `to_id` filled from the names, or
/// `None` when nothing changes and the file is left alone.
pub fn meta_text(text: &[u8], names: &Names) -> Option<Bytes> {
    let values = fields(text);
    let mut updates = Fields::new();
    for side in ["from", "to"] {
        let key = format!("{side}_id").into_bytes();
        if values.get(&key).is_some_and(|v| !v.is_empty()) {
            continue;
        }
        let name = values.get(format!("{side}_name").as_bytes());
        if let Some(id) = names.get(name.map_or(&[][..], Vec::as_slice)) {
            updates.insert(key, id.clone());
        }
    }
    (!updates.is_empty()).then(|| replace_fields(text, &updates))
}

mod journal;
mod turn;
pub use journal::{decode_plan, encode_plan};
#[cfg(test)]
use turn::read_fields;
pub use turn::{turn, turn_rows, waiting, Turn, TurnRow, RETIRED_KEYS, TURN_FORMAT};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::{self, Value};
    use std::process::{Command, Stdio};

    fn b(s: &str) -> Bytes {
        s.as_bytes().to_vec()
    }

    fn perl(script: &str, input: &[u8]) -> Bytes {
        use std::io::Write;
        let mut child = Command::new("perl")
            .args(["-MJSON::PP", "-e", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        out.stdout
    }

    const SUBS: &str = r#"
        sub fields { my ($text) = @_; my %v;
          for (split /\n/, $text) { $v{$1} = $2 if /^([^=]+)=(.*)$/; } return \%v; }
        sub replace_fields { my ($text, $values) = @_;
          my @lines = grep { !/^([^=]+)=/ || !exists $values->{$1} } split /\n/, $text;
          push @lines, map { $_ . "=" . $values->{$_} } grep { length $values->{$_} } sort keys %$values;
          return join("\n", @lines) . "\n"; }
        local $/; my $in = decode_json(<STDIN>);
    "#;

    #[test]
    fn agent_ids_fields_match_perl() {
        let texts = [
            "a=1\nb=2\n",
            "kind=codex\nid=x\nparent=p\n\n\nnoise\n=bad\nparent=q\n",
            "",
            "\n\n",
            "x=\u{e9}\nname==y\r\n",
        ];
        let updates = Fields::from([
            (b("parent"), b("a1")),
            (b("name"), b("")),
            (b("agent_id"), b("a2")),
        ]);
        for text in texts {
            let input = format!(
                r#"{{"t":{}}}"#,
                json::dumps(&Value::String(text.into()), json::Style::Compact)
            );
            let script = format!("{SUBS} binmode STDOUT; my $t = $in->{{t}}; utf8::encode($t); print replace_fields($t, {{parent=>'a1', name=>'', agent_id=>'a2'}}), '|', join(',', map {{ \"$_=\" . fields($t)->{{$_}} }} sort keys %{{fields($t)}});");
            let mut expected = replace_fields(text.as_bytes(), &updates);
            expected.push(b'|');
            let pairs: Vec<Bytes> = fields(text.as_bytes())
                .into_iter()
                .map(|(k, v)| [k, b"=".to_vec(), v].concat())
                .collect();
            expected.extend(pairs.join(&b','));
            assert_eq!(perl(&script, input.as_bytes()), expected, "{text:?}");
        }
    }

    fn sample() -> Plan {
        let mut plan = Plan::default();
        plan.names.insert(b("live"), b("a000000000001"));
        plan.names
            .insert(vec![b'n', 0xe9, b'"', b'\n'], b("a000000000002"));
        plan.records.push(Record {
            old: b("parent"),
            id: b("a000000000003"),
            text: vec![b'k', b'=', 0xff, 0x01, b'\t', b'\\'],
        });
        let pane = Pane {
            name: b("live"),
            id: b("a000000000001"),
            closed: b("parent child"),
        };
        plan.panes.insert(b("%0"), pane);
        plan
    }

    #[test]
    fn agent_ids_journal_replays_across_perl() {
        let plan = sample();
        let ours = encode_plan(&plan);
        let theirs = perl("local $/; print encode_json(decode_json(<STDIN>));", &ours);
        assert_eq!(decode_plan(&theirs), Some(plan.clone()));
        let text = perl(
            "local $/; my $p = decode_json(<STDIN>); binmode STDOUT; print $p->{records}[0]{text};",
            &ours,
        );
        assert_eq!(text, plan.records[0].text);
        assert_eq!(decode_plan(b"{}"), Some(Plan::default()));
        assert_eq!(
            decode_plan(br#"{"names":null,"panes":{"%1":{"closed":null}}}"#)
                .unwrap()
                .panes[&b("%1")],
            Pane::default()
        );
        assert_eq!(decode_plan(b"{"), None);
        assert_eq!(decode_plan(br#"{"records":{}}"#), None);
        assert_eq!(decode_plan(br#"{"names":{"x":["a"]}}"#), None);
        let wide = decode_plan("{\"names\":{\"x\":\"\u{263a}\"}}".as_bytes()).unwrap();
        assert_eq!(wide.names[&b("x")], "\u{263a}".as_bytes());
    }

    fn files() -> Vec<(Bytes, Bytes)> {
        let file = |n: &str, t: &str| (b(n), b(t));
        vec![
            file(
                "a111111111111",
                "kind=claude\nid=id-shaped-conversation\nparent=child\nclosed=102\n",
            ),
            file(
                "a222222222222",
                "agent_id=a222222222222\nname=recovered\nid=recovered-conversation\nclosed=104\n",
            ),
            file(
                "child",
                "kind=codex\nid=child-conversation\nparent=parent\nclosed=101\n",
            ),
            file(
                "live",
                "kind=codex\nid=live-conversation\ndir=/tmp/with spaces\nextra=a=b\n",
            ),
            file(
                "orphan",
                "kind=codex\nid=orphan-conversation\nparent=missing\nclosed=103\n",
            ),
            file(
                "parent",
                "kind=claude\nid=parent-conversation\nclosed=100\n",
            ),
            file(
                "recovered-child",
                "id=recovered-child-conversation\nparent=recovered\nclosed=105\n",
            ),
        ]
    }

    fn counter() -> impl FnMut() -> io::Result<String> {
        let mut n = 0;
        move || {
            n += 1;
            Ok(format!("{:012x}", n / 2 + 0xb00))
        }
    }

    #[test]
    fn agent_ids_plan_maps_names_parents_and_closed() {
        let panes = parse_panes(
            b"%0\tlive\t\tparent child a111111111111\t\n%1\tsh\t\t\t1\n%2\t\t\tlive\t\n",
        );
        assert_eq!(panes.keys().collect::<Vec<_>>(), [&b("%0"), &b("%2")]);
        let files = files();
        let mut used = used_ids(&panes, &files);
        let plan = plan(&panes, &files, &mut used, &mut counter()).unwrap();
        let id = |n: &str| plan.names[&b(n)].clone();
        assert_eq!(id("recovered"), b("a222222222222"));
        assert_eq!(plan.panes[&b("%0")].id, id("live"));
        assert_eq!(plan.panes[&b("%2")], panes[&b("%2")]);
        assert_ne!(id("a111111111111"), b("a111111111111"));
        let ids: BTreeSet<_> = [
            "live",
            "parent",
            "child",
            "orphan",
            "a111111111111",
            "recovered-child",
        ]
        .map(id)
        .into();
        assert_eq!(ids.len(), 6, "fresh IDs never repeat");
        assert!(plan.records.iter().all(|r| r.old != b("a222222222222")));
        let text = |old: &str| {
            record_text(
                plan.records.iter().find(|r| r.old == b(old)).unwrap(),
                &plan.names,
            )
        };
        let child = fields(&text("child"));
        assert_eq!(child[&b("parent")], id("parent"));
        assert_eq!(child[&b("parent_name")], b("parent"));
        assert_eq!(fields(&text("live"))[&b("extra")], b("a=b"));
        let orphan = fields(&text("orphan"));
        assert!(!orphan.contains_key(&b("parent")));
        assert_eq!(orphan[&b("parent_name")], b("missing"));
        assert_eq!(
            fields(&text("recovered-child"))[&b("parent")],
            b("a222222222222")
        );
        closed_maps(&plan, &used);
    }

    fn closed_maps(plan: &Plan, used: &BTreeSet<Bytes>) {
        let id = |n: &str| plan.names[&b(n)].clone();
        let closed = closed_ids(b"parent child a111111111111 parent", &plan.names, used);
        assert_eq!(
            closed,
            [id("parent"), id("child"), id("a111111111111")].join(&b' ')
        );
        assert_eq!(
            closed_ids(b" a999999999999\tunknown ", &plan.names, used),
            b""
        );
    }

    #[test]
    fn agent_ids_meta_gets_ids_once() {
        let names = Names::from([(b("live"), b("a1")), (b("child"), b("a2"))]);
        let meta = meta_text(b"from_name=live\nto_name=child\nkind=request\n", &names).unwrap();
        assert_eq!(
            meta,
            b("from_name=live\nto_name=child\nkind=request\nfrom_id=a1\nto_id=a2\n")
        );
        assert_eq!(meta_text(&meta, &names), None);
        assert_eq!(meta_text(b"from_name=nobody\n", &names), None);
    }

    fn bash_read(line: &str) -> Vec<Bytes> {
        let script =
            r#"IFS='|' read -r a b c d e f g; printf '%s\n' "$a" "$b" "$c" "$d" "$e" "$f" "$g""#;
        let mut child = Command::new("/bin/bash")
            .args(["-c", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write;
        writeln!(child.stdin.take().unwrap(), "{line}").unwrap();
        let out = child.wait_with_output().unwrap().stdout;
        out.split(|&c| c == b'\n')
            .take(7)
            .map(<[u8]>::to_vec)
            .collect()
    }

    #[test]
    fn state_migration_rows_read_like_bash() {
        for line in [
            "%0|1|working||||",
            "%1|1|needs_you|%0|100|1|x|",
            "%2|1|a|b|c|d|e|f|",
            "%3|",
            "%4|1|s|p|q|r|x||",
            "%5|1|s|p|q|r||",
        ] {
            assert_eq!(read_fields(line.as_bytes(), 7), bash_read(line), "{line}");
        }
        let rows = turn_rows(b"%0|1|working||||\n|1|working||||\n%9|1|working||||");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].state, b("working"));
    }

    #[test]
    fn state_migration_turn_rules() {
        let cases = [
            (
                "%0|1|working||||\n",
                Turn::IfWaiting("idle"),
                "waiting top-level becomes idle",
            ),
            (
                "%0|1|working|%0|||\n",
                Turn::IfWaiting("done"),
                "waiting child becomes done",
            ),
            (
                "%0|1|needs_you||||\n",
                Turn::Settle("idle"),
                "ledger-only attention settles",
            ),
            (
                "%0|1|needs_you||||1\n",
                Turn::Keep,
                "explicit attention remains",
            ),
            (
                "%0|1|needs_you||100||\n",
                Turn::Keep,
                "permission attention remains",
            ),
            (
                "%0|1|needs_you|||1|\n",
                Turn::Keep,
                "question attention remains",
            ),
            (
                "%0||needs_you||||\n",
                Turn::Keep,
                "untracked panes keep their state",
            ),
        ];
        for (line, expected, label) in cases {
            assert_eq!(turn(&turn_rows(line.as_bytes())[0]), expected, "{label}");
        }
        assert!(waiting(b"waiting for a worker") && !waiting(b"real work"));
        assert!(!waiting(b"waiting for"));
    }
}
