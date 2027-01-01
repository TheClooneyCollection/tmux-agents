//! The spawn caller over a fake world, transcribed from spawn-split,
//! spawn-for, spawn-name-settings, members and pane-pins: split targets,
//! depth and pins, the caller's own name, missions, members and `--for`.

use super::super::super::parse::Args;
use super::decide::{resolve, Stop};
use super::Caller;
use ta_testkit::{SpawnWorld, System};

const MAIN: &str = "a000000000001";
const SECONDARY: &str = "a000000000002";

/// main (%0, depth 0) and its depth-1 sub agent secondary (%1), connected;
/// secondary is the caller.
fn world() -> SpawnWorld {
    let mut w = SpawnWorld {
        caller: "%1".into(),
        ..SpawnWorld::default()
    };
    w.agent("%0", "main", MAIN);
    w.agent("%1", "secondary", SECONDARY).path = "/work/app".into();
    w.set("%1", "@parent", "%0");
    w.connect("%0", "%1");
    w.depth(MAIN, "0");
    w.depth(SECONDARY, "1");
    w
}

struct Run {
    world: SpawnWorld,
    env: System,
    max: &'static str,
}
impl Run {
    fn new() -> Self {
        Self {
            world: world(),
            env: System::default(),
            max: "3",
        }
    }
    fn var(mut self, k: &str, v: &str) -> Self {
        self.env.vars.insert(k.into(), v.into());
        self
    }
    fn go(&mut self, a: &mut Args) -> Result<Caller, Stop> {
        resolve(&mut self.world, &self.env, a, self.max)
    }
    fn ok(&mut self, mut a: Args) -> Caller {
        self.go(&mut a).unwrap_or_else(|e| panic!("refused: {e:?}"))
    }
    fn die(&mut self, mut a: Args) -> String {
        match self.go(&mut a) {
            Err(Stop::Die(text)) => text,
            other => panic!("not a refusal: {:?}", other.map(|c| c.pane)),
        }
    }
}

fn split(target: &str) -> Args {
    Args {
        split_target: target.into(),
        ..Args::default()
    }
}

#[test]
fn a_split_target_must_be_an_existing_agent() {
    let mut run = Run::new();
    let c = run.ok(split("main"));
    assert_eq!((c.pane.as_str(), c.split.as_str()), ("%1", "%0"));
    assert_eq!(run.ok(split("%0")).split, "%0");
    for bad in ["stale-name", "work:0"] {
        let text = run.die(split(bad));
        assert_eq!(
            text,
            format!("--split needs an existing agent name or pane id: '{bad}'")
        );
    }
    // A pane id reaches tmux, which may not know it.
    assert!(run.die(split("%9")).contains("'%9'"));
    run.world.panes.get_mut("%0").unwrap().shell = true;
    assert_eq!(run.die(split("main")), "%0 is a shell pane");
}

#[test]
fn depth_comes_from_the_callers_record() {
    let mut run = Run::new();
    assert_eq!(run.ok(Args::default()).depth, "1");
    // Without a record the environment, then zero, supplies it.
    let mut run = Run::new().var("TMUX_AGENTS_DEPTH", "2");
    run.world.set("%1", "@agent_id", "");
    assert_eq!(run.ok(Args::default()).depth, "2");
    let mut run = Run::new();
    run.world.set("%1", "@agent_id", "");
    assert_eq!(run.ok(Args::default()).depth, "0");
    // An unreadable record fails quietly, as `set -e` does.
    let mut run = Run::new();
    run.world.records.remove(SECONDARY);
    assert!(matches!(run.go(&mut Args::default()), Err(Stop::Code(1))));
}

#[test]
fn pinned_callers_keep_their_own_depth() {
    let mut run = Run::new()
        .var("TMUX_AGENTS_PINNED", "1")
        .var("TMUX_PANE", "%0");
    assert_eq!(
        run.die(Args::default()),
        "--from does not match the pinned pane"
    );
    let mut run = Run::new()
        .var("TMUX_AGENTS_ID", SECONDARY)
        .var("TMUX_PANE", "%1");
    run.world.set("%1", "@agent_id", "");
    assert_eq!(
        run.die(Args::default()),
        "cannot verify pinned sub agent depth"
    );
    let mut run = Run::new()
        .var("TMUX_AGENTS_ID", SECONDARY)
        .var("TMUX_PANE", "%1");
    assert_eq!(run.ok(Args::default()).depth, "1");
}

#[test]
fn the_depth_limit_stops_deep_helpers() {
    let mut run = Run::new();
    run.max = "1";
    assert_eq!(
        run.die(Args::default()),
        "spawn depth limit (1) reached; do this task yourself"
    );
    run.max = "2";
    assert_eq!(run.ok(Args::default()).depth, "1");
}

#[test]
fn an_unnamed_caller_is_named_so_replies_reach_it() {
    let mut run = Run::new();
    run.world.set("%1", "@agent", "");
    let c = run.ok(Args::default());
    assert!(!c.me.is_empty());
    assert_eq!(run.world.calls(), [format!("set_name %1 {}", c.me)]);
    assert_eq!(c.owner_name, c.me);
}

#[test]
fn missions_must_be_readable() {
    let mut run = Run::new();
    let a = || Args {
        mission: "M3".into(),
        ..Args::default()
    };
    let mut req = a();
    assert!(matches!(run.go(&mut req), Err(Stop::Code(1))));
    run.world.missions.insert("M3".into(), 4);
    assert!(matches!(run.go(&mut a()), Err(Stop::Code(4))));
    run.world.missions.insert("M3".into(), 0);
    run.ok(a());
}

#[test]
fn only_top_level_agents_spawn_members() {
    let member = || Args {
        member: true,
        ..Args::default()
    };
    let mut run = Run::new();
    let text = run.die(member());
    assert_eq!(
        text,
        "only a top-level agent can spawn members; secondary is a sub agent/member"
    );
    run.world.set("%1", "@parent", "");
    run.world.set("%1", "@member", "1");
    assert!(run
        .die(member())
        .contains("secondary is a sub agent/member"));
    run.world.caller = "%0".into();
    assert_eq!(run.ok(member()).depth, "0");
}

#[test]
fn for_names_a_connected_owner_and_takes_the_brief() {
    let for_ = |name: &str| Args {
        for_name: name.into(),
        task: "the task".into(),
        ..Args::default()
    };
    let mut run = Run::new();
    let mut a = for_("main");
    let c = run.go(&mut a).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!((c.owner.as_str(), c.owner_name.as_str()), ("%0", "main"));
    assert_eq!(
        (c.depth.as_str(), c.brief.to_str()),
        ("1", Some("the task"))
    );
    assert!(a.task.is_empty());
    run.world.agent("%2", "stranger", "a000000000003");
    assert_eq!(run.die(for_("stranger")), "'stranger' is not connected");
    assert_eq!(
        run.die(for_("secondary")),
        "--for names you; spawn without it"
    );
    // Named shells are refused before the peer check.
    run.world.panes.get_mut("%2").unwrap().shell = true;
    assert_eq!(run.die(for_("stranger")), "%2 is a shell pane");
}

#[test]
fn interface_roles_get_the_preamble() {
    let mut run = Run::new();
    let mut a = Args {
        role: "interface".into(),
        mission: "M5".into(),
        task: "do it".into(),
        ..Args::default()
    };
    run.world.missions.insert("M5".into(), 0);
    run.go(&mut a).unwrap_or_else(|e| panic!("{e:?}"));
    let task = a.task.to_string_lossy();
    assert!(task.ends_with("\ndo it") && task.contains("M5"), "{task}");
}
