use super::*;
use serde::Deserialize;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Counter {
    n: u64,
    #[serde(default)]
    tag: String,
}

fn scratch() -> std::path::PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("ta-store-{}-{n}", std::process::id()))
}

/// The contract every store keeps; run against both implementations.
fn contract(store: &dyn Store) {
    assert_eq!(read::<Counter>(store, "a/one.json").unwrap(), None);
    write(
        store,
        "a/one.json",
        &Counter {
            n: 1,
            tag: "x".into(),
        },
    )
    .unwrap();
    write(store, "a/two.json", &Counter::default()).unwrap();
    write(store, "a/.hidden", &Counter::default()).unwrap();
    write(store, "a/sub/three.json", &Counter::default()).unwrap();
    let one: Counter = read(store, "a/one.json").unwrap().unwrap();
    assert_eq!(
        one,
        Counter {
            n: 1,
            tag: "x".into()
        }
    );
    assert_eq!(store.keys("a").unwrap(), ["one.json", "sub", "two.json"]);
    assert!(store.keys("none").unwrap().is_empty());
    assert_eq!(store.keys("").unwrap(), ["a"]);

    // A record this version cannot decode reads as missing, and update
    // starts it again from the default.
    store.put("a/bad.json", b"not json").unwrap();
    assert_eq!(read::<Counter>(store, "a/bad.json").unwrap(), None);
    let n = update(store, "a/.lock", "a/bad.json", |c: &mut Counter| {
        c.n += 5;
        c.n
    })
    .unwrap();
    assert_eq!(n, 5);
    update(store, "a/.lock", "a/one.json", |c: &mut Counter| c.n += 1).unwrap();
    assert_eq!(read::<Counter>(store, "a/one.json").unwrap().unwrap().n, 2);

    // Extra fields from a newer writer are ignored on read.
    store
        .put("a/new.json", br#"{"n":3,"tag":"t","later":true}"#)
        .unwrap();
    assert_eq!(read::<Counter>(store, "a/new.json").unwrap().unwrap().n, 3);

    append(
        store,
        "log.jsonl",
        &Counter {
            n: 1,
            tag: String::new(),
        },
    )
    .unwrap();
    store.add("log.jsonl", b"{\"n\":").unwrap();
    append(
        store,
        "log.jsonl",
        &Counter {
            n: 2,
            tag: "two\nlines".into(),
        },
    )
    .unwrap();
    let entries: Vec<Counter> = lines(store, "log.jsonl").unwrap();
    assert_eq!(entries.iter().map(|c| c.n).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(entries[1].tag, "two\nlines");
    assert!(lines::<Counter>(store, "missing.jsonl").unwrap().is_empty());

    store.delete("a/two.json").unwrap();
    store.delete("a/two.json").unwrap();
    assert_eq!(store.get("a/two.json").unwrap(), None);

    for key in ["", "/abs", "a/../b", "./a", "a//b", "a/"] {
        assert!(store.get(key).is_err(), "{key:?}");
        assert!(store.put(key, b"").is_err(), "{key:?}");
    }
}

#[test]
fn memory_store_keeps_the_contract() {
    let store = MemStore::new();
    contract(&store);
    assert!(store.dump().contains_key("log.jsonl"));
}

#[test]
fn dir_store_keeps_the_contract_with_private_files() {
    use std::os::unix::fs::PermissionsExt;
    let root = scratch();
    let store = DirStore::new(&root);
    contract(&store);
    let mode = |p: &str| {
        std::fs::metadata(root.join(p))
            .unwrap()
            .permissions()
            .mode()
            & 0o777
    };
    assert_eq!(mode("a/one.json"), 0o600);
    assert_eq!(mode("log.jsonl"), 0o600);
    assert_eq!(mode("a/sub"), 0o700);
    let staged = std::fs::read_dir(root.join("a"))
        .unwrap()
        .filter_map(|e| e.unwrap().file_name().into_string().ok())
        .filter(|n| n.starts_with(".one.json."))
        .count();
    assert_eq!(staged, 0, "staging file left");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn dir_store_updates_do_not_lose_writes_across_threads() {
    let root = scratch();
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                let store = DirStore::new(&root);
                for _ in 0..25 {
                    update(&store, ".lock", "count.json", |c: &mut Counter| c.n += 1).unwrap();
                }
            });
        }
    });
    let store = DirStore::new(&root);
    assert_eq!(
        read::<Counter>(&store, "count.json").unwrap().unwrap().n,
        100
    );
    std::fs::remove_dir_all(root).unwrap();
}
