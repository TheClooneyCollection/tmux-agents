use super::*;
use crate::mailbox;
use std::collections::BTreeMap;

const AID: &str = "a000000000001";
const ROWS: &[u8] = b"main\tclaude\t\ndesigner\tclaude\t\ninterface\tclaude\t\n\
worker\tcodex\t--x\nreviewer\tclaude\t\nrunner\tclaude\t\nresearcher\tclaude\t\n";

fn roots(dir: &Path) -> Roots {
    Roots {
        base: dir.join("state/tmux-agents"),
        config: dir.join("config/tmux-agents"),
        queue: dir.join("queue"),
    }
}

fn put(path: PathBuf, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

/// A format 1 state with one file of every converted store.
fn seed(r: &Roots) {
    let s = r.base.join("default");
    put(s.join("sessions/.ids-v1"), b"1\n");
    put(
        s.join(format!("sessions/{AID}")),
        b"agent_id=a000000000001\nname=x\xff\n",
    );
    put(
        s.join(format!("mailbox/{AID}/new/1.meta")),
        b"kind=notice\nto_id=a000000000001\n",
    );
    put(
        s.join("commands/c0123456789ab.record"),
        b"command_id=c0123456789ab\nstatus=ok\n",
    );
    let m = r.base.join("missions/proj");
    put(m.join("M1.mission"), b"id=M1\ndoc=a.md\ndoc=b.md\n");
    put(
        m.join("M1.log"),
        b"1\tme\tnote\thi\n[\"2\",\"me\",\"note\",\"new\"]\n",
    );
    put(m.join("M1.tasks"), b"T1\topen\t\t\t\t\t\tdo it\n");
    put(r.config.join("chain-profiles/p.tsv"), ROWS);
    put(r.config.join("chain-profiles/q.tsv"), b"stale");
    put(r.config.join("chain-profiles/q.json"), b"{}");
    put(r.queue.join("default/orphan.msg"), b"no metadata\n");
}

fn tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                files.insert(p.clone(), fs::read(&p).unwrap());
            }
        }
    }
    files
}

fn legacy() -> Vec<Legacy> {
    vec![Legacy {
        name: format!("legacy-{AID}"),
        rows: ROWS.to_vec(),
    }]
}

#[test]
fn a_dry_run_reports_the_plan_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let r = roots(dir.path());
    seed(&r);
    let before = tree(dir.path());
    let report = run(&r, &legacy(), true, "1").unwrap();
    assert_eq!(tree(dir.path()), before);
    for want in [
        "would convert 1 session records",
        "would convert 3 mission",
        "would convert 2 chain profiles",
    ] {
        assert!(
            report.iter().any(|l| l.starts_with(want)),
            "{want}: {report:?}"
        );
    }
    assert!(report
        .iter()
        .any(|l| l.starts_with("lossy UTF-8 in") && l.ends_with("name (original in the backup)")));
    assert!(report.iter().any(|l| l.starts_with("legacy queue file:")));
    assert!(report
        .iter()
        .any(|l| l == "would add chain profile legacy-a000000000001 from chain_legacy"));
}

#[test]
fn migrate_backs_up_converts_and_marks_then_reruns_as_a_no_op() {
    let dir = tempfile::tempdir().unwrap();
    let r = roots(dir.path());
    seed(&r);
    let before = tree(dir.path());
    let report = run(&r, &legacy(), false, "1").unwrap();
    assert_eq!(report.last().unwrap(), "state is format 2");
    let backup = r.base.join(".pre-migrate-1");
    for (path, bytes) in &before {
        let copy = backup::copy_path(&backup, &r, path).unwrap();
        let skip = path.ends_with(".ids-v1") || path.ends_with("q.json");
        assert!(
            skip || fs::read(&copy).unwrap() == *bytes,
            "{}",
            path.display()
        );
    }
    let s = r.base.join("default");
    let record = fs::read(s.join(format!("sessions/{AID}"))).unwrap();
    assert!(record.starts_with(b"{"));
    assert_eq!(
        sessions::read(&s.join("sessions"), AID.as_bytes()).unwrap()[b"name".as_slice()],
        "x\u{fffd}".as_bytes()
    );
    let meta = fs::read_to_string(s.join(format!("mailbox/{AID}/new/1.meta"))).unwrap();
    assert!(
        meta.starts_with('{')
            && mailbox::meta_fields(&meta).contains(&("kind".into(), "notice".into()))
    );
    let log = fs::read(r.base.join("missions/proj/M1.log")).unwrap();
    assert_eq!(
        ta_core::mission::format::rows(log),
        b"1\tme\tnote\thi\n2\tme\tnote\tnew\n"
    );
    let profiles = r.config.join("chain-profiles");
    assert!(profiles.join("p.json").is_file() && !profiles.join("p.tsv").exists());
    assert_eq!(fs::read(profiles.join("q.json")).unwrap(), b"{}");
    assert!(!profiles.join("q.tsv").exists());
    assert!(profiles.join(format!("legacy-{AID}.json")).is_file());
    assert!(
        r.queue.join("default/orphan.msg").is_file(),
        "never dropped"
    );
    assert!(report
        .iter()
        .any(|l| l.starts_with("1 legacy queue files left in place")));
    assert_eq!(
        state_version::read(&r.base).unwrap(),
        state_version::Marker::Format(2)
    );
    assert!(backup.join("complete").is_file() && backup.join("report.txt").is_file());
    fs::remove_file(r.queue.join("default/orphan.msg")).unwrap();
    let again = run(&r, &legacy(), false, "2").unwrap();
    assert_eq!(
        again,
        vec!["state is format 2; nothing to migrate".to_owned()]
    );
}

#[test]
fn an_interrupted_migrate_resumes_into_its_backup() {
    let dir = tempfile::tempdir().unwrap();
    let r = roots(dir.path());
    seed(&r);
    let file = r.base.join(format!("default/sessions/{AID}"));
    let original = fs::read(&file).unwrap();
    let root = backup::open(&r.base, "1").unwrap();
    backup::save(&root, &r, &file).unwrap();
    // The crash came after this record was converted.
    let converted = scan::convert(Kind::Session, &file, &original)
        .unwrap()
        .value;
    fs::write(&file, &converted).unwrap();
    run(&r, &[], false, "2").unwrap();
    assert!(!r.base.join(".pre-migrate-2").exists());
    assert_eq!(
        fs::read(backup::copy_path(&root, &r, &file).unwrap()).unwrap(),
        original
    );
    assert_eq!(fs::read(&file).unwrap(), converted);
}

#[test]
fn servers_with_records_from_before_ids_block_the_migrate() {
    let dir = tempfile::tempdir().unwrap();
    let r = roots(dir.path());
    seed(&r);
    fs::remove_file(r.base.join("default/sessions/.ids-v1")).unwrap();
    let before = tree(dir.path());
    let lines = run(&r, &[], false, "1").unwrap_err();
    assert!(lines[0].contains("server default"));
    assert_eq!(tree(dir.path()), before);
}
