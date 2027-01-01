//! Choosing the closed record to reopen, over a fake: by ID or unique
//! name, never a live or launcher record, and the `--list-closed` table.

use super::super::super::parse::Args;
use super::{closed, list};
use ta_testkit::World;

const MAIN: &str = "a000000000001";
const OLD: &str = "a000000000002";
const TWIN: &str = "a000000000003";
const LIVE: &str = "a000000000004";

/// A record with these fields, replacing any earlier one.
fn record(w: &mut World, id: &str, fields: &[(&str, &str)]) {
    let map = fields.iter().map(|(k, v)| (k.to_string(), v.to_string()));
    w.records.insert(id.into(), map.collect());
}

/// main is live in %0; worker (OLD) closed under it; a live helper.
fn world() -> World {
    let mut w = World::<()>::default();
    w.agent("%0", "main", MAIN);
    w.agent("%4", "helper", LIVE);
    record(&mut w, MAIN, &[("name", "main"), ("id", "t0")]);
    let worker = [
        ("name", "worker"),
        ("id", "t2"),
        ("closed", "100"),
        ("dir", "/p"),
    ];
    record(
        &mut w,
        OLD,
        &[
            &worker[..],
            &[("parent", MAIN), ("parent_name", "old-main")],
        ]
        .concat(),
    );
    record(&mut w, LIVE, &[("name", "helper"), ("id", "t4")]);
    w
}

fn by_name(name: &str) -> Args {
    Args {
        resume: name.into(),
        ..Args::default()
    }
}

fn by_id(id: &str) -> Args {
    Args {
        resume_id: id.into(),
        ..Args::default()
    }
}

#[test]
fn a_closed_record_is_found_by_id_or_unique_name() {
    let mut w = world();
    assert_eq!(closed(&mut w, &by_id(OLD)), Ok(OLD.into()));
    assert_eq!(closed(&mut w, &by_name("worker")), Ok(OLD.into()));
    assert!(w.err.is_empty());
}

#[test]
fn live_launcher_and_unknown_records_are_refused() {
    let refused = |w: &mut World, a: Args, text: &str| {
        assert_eq!(closed(w, &a), Err(1));
        assert_eq!(std::mem::take(&mut w.err), format!("tmux-spawn: {text}\n"));
    };
    let mut w = world();
    refused(
        &mut w,
        by_id(LIVE),
        &format!("'{LIVE}' has no closed record or is still open"),
    );
    refused(
        &mut w,
        by_id("a00000000000f"),
        "'a00000000000f' has no closed record or is still open",
    );
    refused(&mut w, by_id("../x"), "invalid agent id '../x'");
    refused(&mut w, by_id(""), "invalid agent id ''");
    // A live namesake is never chosen by name.
    refused(
        &mut w,
        by_name("helper"),
        "no closed record of a sub agent named 'helper'",
    );
    w.records
        .get_mut(OLD)
        .unwrap()
        .insert("launcher".into(), "1".into());
    refused(
        &mut w,
        by_name("worker"),
        "no closed record of a sub agent named 'worker'",
    );
    refused(
        &mut w,
        by_id(OLD),
        &format!("'{OLD}' has no closed record or is still open"),
    );
}

#[test]
fn several_closed_namesakes_are_listed_for_resume_id() {
    let mut w = world();
    record(
        &mut w,
        TWIN,
        &[
            ("name", "worker"),
            ("closed", "200"),
            ("dir", "/q"),
            ("parent_name", "gone"),
        ],
    );
    assert_eq!(closed(&mut w, &by_name("worker")), Err(1));
    let expected = format!(
        "Several closed agents are named 'worker'; choose --resume-id:\n\
         {OLD}\tworker\t100\tmain\t/p\n{TWIN}\tworker\t200\tgone\t/q\n"
    );
    assert_eq!(w.err, expected);
}

#[test]
fn list_closed_shows_resumable_records_with_current_parent_names() {
    let mut w = world();
    // Parent closed too: its recorded name stands in for the live label.
    w.panes.remove("%0");
    record(&mut w, MAIN, &[("name", "main-then"), ("closed", "5")]);
    record(&mut w, TWIN, &[("name", "no-thread"), ("closed", "200")]);
    record(&mut w, "not-an-id", &[("name", "x"), ("id", "t")]);
    list(&mut w).unwrap();
    let rows = format!("id\tname\tclosed\tparent\tproject\n{OLD}\tworker\t100\tmain-then\t/p\n");
    assert_eq!(w.out, rows, "no thread, no row; the live helper stays out");
    // A live parent's label wins over the recorded name.
    let mut w = world();
    w.agent("%0", "renamed", MAIN);
    list(&mut w).unwrap();
    assert!(
        w.out
            .ends_with(&format!("{OLD}\tworker\t100\trenamed\t/p\n")),
        "{}",
        w.out
    );
}

#[test]
fn an_unreadable_parent_record_fails_the_row() {
    let mut w = world();
    w.panes.remove("%0");
    w.records.remove(MAIN);
    assert_eq!(list(&mut w), Err(1));
    assert_eq!(w.out, "id\tname\tclosed\tparent\tproject\n");
}
