//! The `tests/agents_mcp.py` end-to-end cases with no other cargo match:
//! a PATH-mismatched tmux-ask, concurrent and replied sends between stdio
//! clients, and unregistered identities.
use super::*;
use crate::identity::Server;
use std::{env, fs, os::unix::fs::PermissionsExt, path::PathBuf, thread};
use ta_store::registry::{self as reg, put, Panes, Row};

struct NoPanes;
impl Panes for NoPanes {
    fn rows(&mut self, _: &str, _: &str) -> reg::Result<Vec<Row>> {
        Ok(vec![])
    }
    fn set(&mut self, _: &str, _: &[String], _: bool) -> reg::Result<Vec<(String, String)>> {
        Ok(vec![])
    }
}

struct Root(PathBuf);
impl Root {
    fn new(name: &str) -> Self {
        let root = env::temp_dir().join(format!("ta-mcp-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root); // a killed run's leftover under a reused pid
        fs::create_dir_all(root.join("registry")).unwrap();
        Self(root)
    }
    fn server(&self, bound: Option<&str>) -> Server<NoPanes> {
        Server {
            root: self.0.clone(),
            stubs: Some(self.0.join("bin")),
            pane: None,
            name: None,
            bound: bound.map(Into::into),
            cli_sender: String::new(),
            panes: NoPanes,
            structured: true,
            dispatch: false,
        }
    }
    /// Register `name`; `peer` is the TMUX_AGENTS_MCP_PEERS link it would get.
    fn register(&self, name: &str, peer: Option<&str>) -> String {
        let mut server = self.server(None);
        server
            .base_call("register", &args(&[("name", name)]))
            .unwrap();
        let id = server.bound.unwrap();
        if let Some(peer) = peer {
            let path = self.0.join(format!("registry/{id}.json"));
            let mut record = reg::read_record(&path).unwrap();
            put(&mut record, "peers", V::Array(vec![s(peer)]));
            fs::write(path, reg::dumps(&record)).unwrap();
        }
        id
    }
}
impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn args(pairs: &[(&str, &str)]) -> Map {
    let mut map = Map::new();
    for (key, value) in pairs {
        put(&mut map, key, s(value));
    }
    map
}

fn send_as(root: &Root, id: &str, from: &str, to: &str, text: &str, kind: &str) -> String {
    let fields = [("from", from), ("to", to), ("text", text), ("kind", kind)];
    let sent = root
        .server(Some(id))
        .base_call("send", &args(&fields))
        .unwrap();
    let V::Object(sent) = sent else {
        panic!("{sent:?}")
    };
    field(&sent, "id").into()
}

fn texts(root: &Root, id: &str) -> Vec<String> {
    let mail = root
        .server(Some(id))
        .base_call("inbox", &Map::new())
        .unwrap();
    let V::Array(mail) = mail else {
        panic!("{mail:?}")
    };
    let text = |m: &V| match m {
        V::Object(m) => field(m, "text").to_owned(),
        _ => panic!("{m:?}"),
    };
    mail.iter().map(text).collect()
}

fn script(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn pane(id: &str, name: &str, pane: &str, peer: &str) -> Map {
    let mut r = args(&[("agent_id", id), ("name", name), ("address", pane)]);
    put(&mut r, "peers", V::Array(vec![s(peer)]));
    r
}

#[test]
fn pane_send_runs_the_stub_tmux_ask_not_path() {
    let root = Root::new("sibling");
    let bin = root.0.join("bin");
    let ask = bin.join("tmux-ask");
    script(
        &ask,
        "printf '%s\\n' \"$TMUX_ASK_MCP_ID\" \"$@\" >\"$0.args\"\ncat >\"$0.text\"\n",
    );
    // A desktop MCP client may see a different installation on PATH.
    script(&root.0.join("decoy/tmux-ask"), "exit 91\n");
    let decoy = format!(
        "{}:{}",
        root.0.join("decoy").display(),
        env::var("PATH").unwrap()
    );
    let me = pane("a000000000001", "main", "tmux:%0", "a000000000002");
    let child = pane("a000000000002", "child", "tmux:%1", "a000000000001");
    let fields = [
        ("from", "main"),
        ("to", "child"),
        ("text", "hello"),
        ("kind", "request"),
    ];
    let deliver = |me: &Map| {
        send(
            &root.0,
            Some(&bin),
            &mut me.clone(),
            &[me.clone(), child.clone()],
            &args(&fields),
        )
    };
    let mut delivery = deliver(&me).unwrap();
    let Some(Action::Run(cmd)) = &mut delivery.command else {
        panic!("not a tmux-ask run")
    };
    assert_eq!(cmd.get_program(), ask.as_os_str());
    cmd.env("PATH", &decoy);
    let id = delivery.id.clone();
    delivery.finish("hello").unwrap();
    let argv = fs::read_to_string(bin.join("tmux-ask.args")).unwrap();
    assert_eq!(argv, format!("{id}\n--from\nmain\nchild\n"));
    assert_eq!(
        fs::read_to_string(bin.join("tmux-ask.text")).unwrap(),
        "hello"
    );
    // A failing adapter is a tool error naming its exit status.
    script(&ask, "exit 91\n");
    let failed = deliver(&me).unwrap().finish("hello").unwrap_err();
    assert!(
        format!("{failed:?}").contains("non-zero exit status 91"),
        "{failed:?}"
    );
}

#[test]
fn concurrent_sends_each_reach_the_mailbox_once() {
    let root = Root::new("concurrent");
    let one = root.register("one", None);
    let two = root.register("two", Some(&one));
    let ids: Vec<String> = thread::scope(|scope| {
        let send = |i: usize| {
            let (root, one) = (&root, &one);
            scope.spawn(move || send_as(root, one, "one", "two", &format!("m{i}"), "request"))
        };
        let senders: Vec<_> = (0..8).map(send).collect();
        senders.into_iter().map(|s| s.join().unwrap()).collect()
    });
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 8, "{ids:?}");
    let mut got = texts(&root, &two);
    got.sort();
    assert_eq!(got, (0..8).map(|i| format!("m{i}")).collect::<Vec<_>>());
}

#[test]
fn reply_leaves_unrelated_mail_pending() {
    let root = Root::new("reply");
    let one = root.register("one", None);
    let two = root.register("two", Some(&one));
    send_as(&root, &one, "one", "two", "first", "request");
    send_as(&root, &one, "one", "two", "second", "request");
    send_as(&root, &two, "two", "one", "answer", "reply");
    assert_eq!(texts(&root, &two), ["second"]);
    assert_eq!(texts(&root, &one), ["answer"]);
}

#[test]
fn unregistered_identities_name_the_reset() {
    let root = Root::new("unregistered");
    let hint = "unset TMUX_AGENTS_NAME TMUX_PANE";
    let error = |server: &mut Server<NoPanes>, method: &str| {
        let e = server
            .base_call(method, &args(&[("name", "free")]))
            .unwrap_err();
        format!("{e:?}")
    };
    // An unregistered pane, and a name with no live record, both point at it.
    for (pane, name) in [(Some("%99"), "unregistered"), (None, "missing")] {
        let mut server = root.server(None);
        (server.pane, server.name) = (pane.map(Into::into), Some(name.into()));
        for method in ["whoami", "register"] {
            let e = error(&mut server, method);
            assert!(e.contains(hint), "{pane:?} {method}: {e}");
        }
    }
    let e = error(&mut root.server(None), "whoami");
    assert!(e.contains("register_first"), "{e}");
}
