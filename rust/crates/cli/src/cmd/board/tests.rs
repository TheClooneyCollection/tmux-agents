//! One board snapshot over a fake world, transcribed from board-data,
//! board-hidden-review and board-watch.
use super::*;
use ta_testkit::BoardWorld;

struct Run {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    w: BoardWorld,
}

/// A board pane row: pane N named NAME in STATE, on mission MISSION.
fn row(n: u32, name: &str, state: &str, mission: &str, path: &str) -> Vec<String> {
    let id = format!("a{n:012x}");
    let pane = format!("%{n}");
    let fields = [
        "P",
        &pane,
        name,
        "0",
        "-",
        state,
        "-",
        "agents-project",
        "Writing docs",
        path,
        "work:0",
        "-",
        "-",
        "@0",
        &id,
        "140",
        "",
        "",
        "",
        "",
        "80",
        "0",
        "1",
        "0",
        "-",
        "-",
        "-",
        "-",
        "140",
        "worker",
        mission,
    ];
    fields.iter().map(|s| s.to_string()).collect()
}

impl Run {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let state = root.join("state/tmux-agents/socket");
        fs::create_dir_all(state.join("sessions")).unwrap();
        fs::create_dir_all(root.join("missions/project")).unwrap();
        fs::create_dir_all(root.join("repo")).unwrap();
        let mut w = BoardWorld::new(&state);
        w.projects.insert(root.join("repo"), "project".into());
        Self { _tmp: tmp, root, w }
    }
    fn repo(&self) -> String {
        self.root.join("repo").display().to_string()
    }
    fn mission(&self, id: &str, fields: &str) {
        let dir = self.root.join("missions/project");
        let text = format!("id={id}\nowner=main\ncreated=100\nupdated=100\n{fields}");
        fs::write(dir.join(format!("{id}.mission")), text).unwrap();
    }
    fn request(&self, detailed: bool) -> Request {
        Request {
            opt: Options {
                detailed,
                ..Options::default()
            },
            render: ta_core::board::render::Options::default(),
            view: "current".into(),
            dir: self.root.join("missions/project").display().to_string(),
            limit: "5".into(),
            cache: None,
            selection: None,
            prefix: "agents".into(),
            columns: Some("80".into()),
        }
    }
    fn go(&mut self, req: &Request) -> Result<String, String> {
        let mut out = Vec::new();
        snapshot(&mut self.w, req, &mut out)?;
        Ok(String::from_utf8(out).unwrap())
    }
    fn json(&mut self) -> Value {
        let text = self.go(&self.request(true)).unwrap();
        json::parse(&text).unwrap()
    }
}

fn names(v: &Value, key: &str) -> Vec<String> {
    let project = &v.get("projects").unwrap()[0];
    let items = project
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    items
        .iter()
        .map(|a| {
            a.get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

/// The mission with ID in the first project.
fn mission(v: &Value, id: &str) -> Value {
    let missions = v.get("projects").unwrap()[0]
        .get("missions")
        .and_then(Value::as_array)
        .unwrap();
    missions
        .iter()
        .find(|m| text(m, &["id"]) == id)
        .cloned()
        .unwrap()
}

fn text(v: &Value, path: &[&str]) -> String {
    let mut v = v;
    for key in path {
        v = match key.parse::<usize>() {
            Ok(i) => &v[i],
            Err(_) => v.get(key).unwrap_or(&Value::Null),
        };
    }
    match v {
        Value::String(s) => s.clone(),
        other => json::dumps(other),
    }
}

#[test]
fn the_dossier_joins_live_panes_and_closed_records() {
    let mut r = Run::new();
    r.mission(
        "M1",
        "title=Dossier\nstatus=needs-decision\ngoal=Explain the work\n",
    );
    r.mission("M2", "title=Legacy\nstatus=design\n");
    r.w.rows = Ok(vec![row(
        1,
        "codex-project-live",
        "needs_you",
        "M1",
        &r.repo(),
    )]);
    let closed = format!("name=codex-project-closed\nkind=codex\nrole=reviewer\nmission=M1\ndir={}\nstarted=50\nclosed=150\n", r.repo());
    fs::write(r.w.state.join("sessions/a000000000009"), closed).unwrap();
    fs::write(
        r.w.state.join("sessions/not-an-id"),
        "name=ignored\nmission=M1\n",
    )
    .unwrap();
    let v = r.json();
    assert_eq!(text(&v, &["view"]), "current");
    assert_eq!(names(&v, "agents"), ["codex-project-live"]);
    let m1 = &mission(&v, "M1");
    assert_eq!(text(m1, &["goal"]), "Explain the work");
    assert_eq!(text(m1, &["needs_you"]), "true");
    let crew: Vec<_> = (0..2)
        .map(|i| text(m1, &["crew", &i.to_string(), "name"]))
        .collect();
    assert!(
        crew.contains(&"codex-project-live".into())
            && crew.contains(&"codex-project-closed".into()),
        "{crew:?}"
    );
    let closed = (0..2)
        .find(|i| text(m1, &["crew", &i.to_string(), "name"]) == "codex-project-closed")
        .unwrap();
    let field = |k| text(m1, &["crew", &closed.to_string(), k]);
    assert_eq!(
        (field("status"), field("first"), field("last")),
        ("gone".into(), "50".into(), "150".into())
    );
    let m2 = &mission(&v, "M2");
    assert_eq!(
        (text(m2, &["id"]), text(m2, &["goal"]), text(m2, &["docs"])),
        ("M2".into(), "".into(), "[]".into())
    );
}

#[test]
fn the_text_board_shows_the_goal_under_the_title() {
    let mut r = Run::new();
    r.mission(
        "M1",
        "title=Dossier\nstatus=active\ngoal=Explain the work\n",
    );
    let out = r.go(&r.request(false)).unwrap();
    let lines: Vec<_> = out.lines().collect();
    let title = lines
        .iter()
        .position(|l| l.starts_with("M1  "))
        .unwrap_or_else(|| panic!("{out}"));
    assert_eq!(lines[title + 1], "  Explain the work", "{out}");
    assert!(
        r.w.git.calls.borrow().is_empty(),
        "the plain board reads no git"
    );
}

#[test]
fn no_project_prints_an_empty_board() {
    let mut r = Run::new();
    for dir in ["", "/missions/"] {
        let req = Request {
            dir: dir.into(),
            ..r.request(true)
        };
        assert_eq!(
            r.go(&req).unwrap(),
            "{\"projects\":[],\"view\":\"current\"}\n"
        );
        r.w.cwd = Some("/work/here".into());
        let req = Request {
            dir: dir.into(),
            ..r.request(false)
        };
        assert_eq!(
            r.go(&req).unwrap(),
            "board: cannot resolve a project for /work/here\n"
        );
        r.w.cwd = None;
        assert!(r.go(&req).is_err(), "no working directory");
    }
}

#[test]
fn snapshot_failures_are_reported() {
    let mut r = Run::new();
    r.mission("M1", "title=x\nstatus=active\n");
    r.w.rows = Err("tmux".into());
    assert_eq!(
        r.go(&r.request(true)).unwrap_err(),
        "cannot read pane snapshot"
    );
    let mut short = row(1, "w", "working", "M1", &r.repo());
    short.truncate(27);
    r.w.rows = Ok(vec![short]);
    assert_eq!(
        r.go(&r.request(true)).unwrap_err(),
        "cannot read pane snapshot"
    );
    r.w.rows = Ok(vec![row(1, "w", "working", "M1", &r.repo())]);
    r.w.probe_fails = true;
    assert_eq!(
        r.go(&r.request(true)).unwrap_err(),
        "cannot read local visibility options"
    );
    r.w.probe_fails = false;
    r.w.vanished.push("%1".into());
    assert_eq!(
        r.go(&r.request(true)).unwrap_err(),
        "incomplete local visibility options"
    );
}

#[test]
fn hidden_panes_and_windows_leave_the_board() {
    for location in ["%1", "@0"] {
        let mut r = Run::new();
        r.mission("M1", "title=x\nstatus=active\n");
        r.w.rows = Ok(vec![row(
            1,
            "codex-project-live",
            "working",
            "M1",
            &r.repo(),
        )]);
        assert_eq!(names(&r.json(), "agents"), ["codex-project-live"]);
        r.w.hidden.push(location.into());
        assert!(names(&r.json(), "agents").is_empty(), "{location}");
    }
}

#[test]
fn unprefixed_sessions_resolve_their_project_through_the_cache() {
    let mut r = Run::new();
    r.mission("M1", "title=x\nstatus=active\n");
    let mut live = row(1, "codex-project-live", "working", "M1", &r.repo());
    live[7] = "work".into();
    r.w.rows = Ok(vec![live]);
    let cache = r.root.join("cache.json");
    let req = Request {
        cache: Some(cache.display().to_string()),
        ..r.request(true)
    };
    fs::write(&cache, "").unwrap();
    r.go(&req).unwrap();
    let saved = json::parse(&fs::read_to_string(&cache).unwrap()).unwrap();
    assert_eq!(
        text(&saved, &[&r.repo()]),
        "project",
        "the lookup is cached"
    );
    r.w.projects.clear();
    let v = json::parse(&r.go(&req).unwrap()).unwrap();
    assert_eq!(
        names(&v, "agents"),
        ["codex-project-live"],
        "served from the cache"
    );
    let fresh = Request {
        cache: None,
        ..r.request(true)
    };
    assert_eq!(r.go(&fresh).unwrap_err(), "cannot resolve project");
    fs::write(&cache, "not json").unwrap();
    assert_eq!(r.go(&req).unwrap_err(), "invalid project cache");
}

#[test]
fn the_detailed_board_finds_the_repo_from_here_first() {
    let mut r = Run::new();
    r.mission("M1", "title=x\nstatus=active\n");
    r.w.rows = Ok(vec![row(
        1,
        "codex-project-live",
        "working",
        "M1",
        &r.repo(),
    )]);
    r.w.cwd = Some("/here".into());
    r.w.git.roots.insert("/here".into(), "/repo-here".into());
    r.w.git.roots.insert(r.repo(), "/repo-pane".into());
    assert_eq!(text(&r.json(), &["projects", "0", "repo"]), "/repo-here");
    assert_eq!(r.w.git.calls.borrow()[0], "root /here");
    r.w.git.roots.remove("/here");
    assert_eq!(
        text(&r.json(), &["projects", "0", "repo"]),
        "/repo-pane",
        "then the panes' paths"
    );
}

#[test]
fn the_width_comes_from_columns_then_the_pane_then_the_environment() {
    let mut r = Run::new();
    r.w.rows = Ok(vec![row(1, "w", "idle", "-", &r.repo())]);
    let req = |r: &Run, columns: Option<&str>| Request {
        view: "running".into(),
        columns: columns.map(Into::into),
        ..r.request(false)
    };
    assert_eq!(r.go(&req(&r, Some("7"))).unwrap(), "Nothing\n");
    r.w.env.insert("TMUX_PANE".into(), "%1".into());
    let mut narrow = row(1, "w", "idle", "-", &r.repo());
    narrow[28] = "12".into();
    r.w.rows = Ok(vec![narrow]);
    assert_eq!(
        r.go(&req(&r, None)).unwrap(),
        "Nothing runn\n",
        "the pane's width"
    );
    r.w.env.insert("TMUX_PANE".into(), "%9".into());
    r.w.env.insert("COLUMNS".into(), "4".into());
    assert_eq!(r.go(&req(&r, None)).unwrap(), "Noth\n");
    r.w.env.remove("COLUMNS");
    assert_eq!(
        r.go(&req(&r, None)).unwrap(),
        "Nothing running right now\n",
        "80 by default"
    );
}
