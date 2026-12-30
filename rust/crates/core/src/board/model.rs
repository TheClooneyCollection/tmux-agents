//! Board data model before the snapshot: mission records, ordering, agent
//! status and the web scopes (`bin/tmux_agents_board.py` up to `Snapshot`).
//!
//! Records are JSON objects. Their strings are in mission decode form
//! (`mission::record::decode`), so bytes that are not UTF-8 stay reversible
//! the way Python's surrogateescape keeps them. Git and tmux reads come in as
//! arguments: `Git` for history and documents, a runner for visibility.
mod agents;
mod docs;
mod hidden;
mod python;
mod records;
mod value;
mod web;

pub use agents::{attention_count, flatten, mission_needs, model, walk};
pub use hidden::hidden_locations;
pub use records::{metadata, ordered, parse_limit, records};
pub use value::{clean, get};
pub use web::web_view;

use crate::json::Value;
use std::fmt::Display;
use std::path::Path;

pub type Record = Vec<(String, Value)>;

const COLUMNS: [&str; 31] = [
    "P",
    "#{pane_id}",
    "#{?@agent,#{@agent},-}",
    "#{pane_dead}",
    "#{?@perm_since,#{@perm_since},-}",
    "#{?@state,#{@state},-}",
    "#{?@parent,#{@parent},-}",
    "#{session_name}",
    "#{?@activity,#{@activity},-}",
    "#{pane_current_path}",
    "#{session_name}:#{window_index}",
    "#{?@attention_since,#{@attention_since},-}",
    "#{?@msg_waiting_since,#{@msg_waiting_since},-}",
    "#{window_id}",
    "#{?@agent_id,#{@agent_id},-}",
    "#{@state_since}",
    "#{@worked}",
    "#{@last_turn}",
    "#{@turns}",
    "#{@turn_start}",
    "#{@started}",
    "#{?@member,#{@member},0}",
    "#{?@tracked,#{@tracked},0}",
    "#{?@shell,#{@shell},0}",
    "-",
    "-",
    "-",
    "-",
    "#{pane_width}",
    "#{@role}",
    "#{@mission}",
];

/// The tmux `list-panes -F` format whose rows the snapshot reads.
pub fn projection() -> String {
    COLUMNS.join("\t")
}

/// Git reads the model needs, supplied by `ta-store` (`board_git`).
pub trait Git {
    fn repo_root(&self, path: &str) -> String;
    /// `{"commits": [...], "docs": [{"path": ..., "source": "branch"}]}`.
    fn history(
        &self,
        repo: &str,
        branch: &str,
        texts: &[String],
        state: &Path,
        slot: &str,
    ) -> Value;
    /// (`repo` or `worktree`, display path), or none when it is not a document.
    fn document(
        &self,
        path: &str,
        repo: &str,
        worktree: &str,
        existing: bool,
    ) -> Option<(String, String)>;
}

/// Runs `tmux ARGS`. None means tmux exited with a failure status.
pub type Run<'a> = dyn Fn(&[String]) -> Option<Vec<u8>> + 'a;

/// Board status of a `projection()` row.
pub fn status(row: &[String], running: bool) -> String {
    if row[4] != "-" {
        return "permission".into();
    }
    if row[12] != "-" {
        return "message waiting".into();
    }
    if row[22] != "1" {
        return "-".into();
    }
    if matches!(row[5].as_str(), "idle" | "done" | "working" | "needs_you") {
        return row[5].replace('_', " ");
    }
    if running { "-" } else { "working" }.into()
}

pub fn tsv(parts: &[&dyn Display]) -> String {
    parts
        .iter()
        .map(|p| p.to_string())
        .collect::<Vec<_>>()
        .join("\t")
}

#[cfg(test)]
mod tests {
    use super::agents::b64decode;
    use super::python::py_number;
    use super::value::{items, num, obj, s, text};
    use super::*;
    use crate::json::{dumps, Style};
    use std::collections::{HashMap, HashSet};
    use std::fs;
    use std::path::PathBuf;

    struct NoGit;
    impl Git for NoGit {
        fn repo_root(&self, _: &str) -> String {
            String::new()
        }
        fn history(&self, _: &str, _: &str, _: &[String], _: &Path, _: &str) -> Value {
            obj(&[
                ("commits", Value::Array(vec![])),
                ("docs", Value::Array(vec![])),
            ])
        }
        fn document(&self, path: &str, _: &str, _: &str, _: bool) -> Option<(String, String)> {
            Some(("repo".into(), path.into()))
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ta-board-model-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn compact(v: &Value) -> String {
        dumps(v, Style::Compact)
    }

    fn row(cells: &[(usize, &str)]) -> Vec<String> {
        let mut r = vec!["-".to_owned(); 31];
        for (i, v) in cells {
            r[*i] = (*v).into();
        }
        r
    }

    #[test]
    fn family_order_without_root() {
        let rows = [("M1-10", 40), ("M1-2", 20), ("M2", 25), ("M3", 20)]
            .map(|(id, date)| obj(&[("id", s(id)), ("created", s(&date.to_string()))]));
        let ids: Vec<String> = ordered(rows.to_vec(), false)
            .iter()
            .map(|m| text(get(m, "id")).to_owned())
            .collect();
        assert_eq!(ids, ["M2", "M3", "M1-2", "M1-10"]);
    }

    #[test]
    fn record_and_log_contract() {
        let dir = scratch("record");
        let body =
            "id=M1\ntitle=任务\nstatus=active\nowner=test\ncreated=1\nupdated=2\nextra=a=b\n";
        fs::write(dir.join("M1.mission"), body).unwrap();
        let log = [
            "invalid",
            "1\tx\tspawn\tspawned y (worker)",
            "2\ty\treport\t{\"summary\":\"ok\"}",
        ];
        fs::write(dir.join("M1.log"), log.join("\n")).unwrap();
        let (rows, _) = records(&dir, "", &dir, false, b"7", 0, &NoGit);
        let [m] = rows.as_slice() else {
            panic!("{rows:?}")
        };
        let logged: Vec<&str> = items(get(m, "log")).iter().map(|l| text(Some(l))).collect();
        assert_eq!(logged, log);
        assert_eq!(
            (text(get(m, "latest")), text(get(m, "extra"))),
            ("ok", "a=b")
        );
        assert_eq!(text(get(m, "title")), "任务");
        assert_eq!(get(m, "helpers"), Some(&num(1)));
        assert_eq!(get(m, "helper_limit"), Some(&num(7)));
        let entries = items(get(m, "entries"));
        let times: Vec<&Value> = entries.iter().filter_map(|e| get(e, "time")).collect();
        assert_eq!(times, [&num(1), &num(2)]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn created_type_follows_legacy_family_comparison() {
        let dir = scratch("created");
        let missions = [
            ("M1", "done"),
            ("M1-1", "done"),
            ("M1-2", "active"),
            ("M2-10", "active"),
            ("M2-2", "done"),
            ("M3-1", "active"),
        ];
        for (id, status) in missions {
            let body = format!(
                "id={id}\ntitle=test\nowner=test\nstatus={status}\ncreated=17\nupdated=23\nturns=4\n"
            );
            fs::write(dir.join(format!("{id}.mission")), body).unwrap();
        }
        fs::write(dir.join("M1-1.log"), "42\tworker\tdone\tfinished\n").unwrap();
        let (rows, _) = records(&dir, "", &dir, true, b"", 0, &NoGit);
        let created: Vec<String> = rows
            .iter()
            .map(|m| {
                format!(
                    "{}={}",
                    text(get(m, "id")),
                    compact(get(m, "created").unwrap())
                )
            })
            .collect();
        let want = [
            "M3-1=\"17\"",
            "M2-2=\"17\"",
            "M2-10=17",
            "M1=\"17\"",
            "M1-1=17",
            "M1-2=17",
        ];
        assert_eq!(created, want);
        assert!(rows.iter().all(|m| get(m, "turns") == Some(&s("4"))));
        fs::remove_dir_all(dir).unwrap();
    }

    /// The model half of the Python case: updated stays a string and the
    /// done time comes from the log. The snapshot's done sort is T24's.
    #[test]
    fn updated_type_follows_legacy_done_sort() {
        let dir = scratch("updated");
        for (id, status) in [("M1", "active"), ("M2", "done"), ("M3", "done")] {
            let body = format!(
                "id={id}\ntitle=test\nowner=test\nstatus={status}\ncreated=1\nupdated=23\n"
            );
            fs::write(dir.join(format!("{id}.mission")), body).unwrap();
        }
        fs::write(dir.join("M3.log"), "42\tworker\tdone\tfinished\n").unwrap();
        let (rows, _) = records(&dir, "", &dir, true, b"", 0, &NoGit);
        let seen: Vec<String> = rows
            .iter()
            .map(|m| {
                let (id, updated) = (text(get(m, "id")), compact(get(m, "updated").unwrap()));
                format!("{id}={updated}:{}", compact(get(m, "done_time").unwrap()))
            })
            .collect();
        assert_eq!(seen, ["M3=\"23\":42", "M2=\"23\":0", "M1=\"23\":0"]);
        fs::remove_dir_all(dir).unwrap();
    }

    /// The model half of the Python case: the parent walk stops at a cycle
    /// and hidden panes come from tmux markers. Placement is T24's.
    #[test]
    fn cycle_and_hidden_parent() {
        let parents: HashMap<&str, &str> = [("%1", "%2"), ("%2", "%1")].into();
        assert_eq!(walk("%2", |p| parents.get(p).copied()), ["%2", "%1"]);
        assert_eq!(walk("%9", |p| parents.get(p).copied()), Vec::<&str>::new());
        let rows = [
            row(&[(1, "%1"), (13, "@0")]),
            row(&[(1, "%2"), (13, "@0")]),
            row(&[(1, "a0123456789ab"), (13, "@7")]),
        ];
        let calls = std::cell::RefCell::new(Vec::new());
        let run = |args: &[String]| {
            calls.borrow_mut().push(args.join(" "));
            let out = "@hidden 1\nboard-hidden:p1:%1\nboard-hidden:p2:%2\nboard-hidden:w0:@0\n";
            Some(out.as_bytes().to_vec())
        };
        let hidden = hidden_locations(&rows, &run).unwrap();
        assert_eq!(hidden, HashSet::from(["%1".to_owned()]));
        let want = concat!(
            "show-options -pq -t %1 @hidden ; display-message -p -t %1 board-hidden:p1:#{pane_id} ; ",
            "show-options -pq -t %2 @hidden ; display-message -p -t %2 board-hidden:p2:#{pane_id} ; ",
            "show-options -wq -t @0 @hidden ; display-message -p -t @0 board-hidden:w0:#{window_id}"
        );
        assert_eq!(calls.borrow().as_slice(), [want]);
    }

    #[test]
    fn hidden_location_failures() {
        let one = |pane: &str| [row(&[(1, pane), (13, "@1")])];
        let fail = |_: &[String]| -> Option<Vec<u8>> { None };
        assert_eq!(
            hidden_locations(&one("x"), &fail),
            Err("invalid location ID")
        );
        let unread = Err("cannot read local visibility options");
        assert_eq!(hidden_locations(&one("%1"), &fail), unread);
        let short = |_: &[String]| Some(b"@hidden 1\n".to_vec());
        let incomplete = Err("incomplete local visibility options");
        assert_eq!(hidden_locations(&one("%1"), &short), incomplete);
        let extra = |_: &[String]| Some(b"board-hidden:p1:%1\nboard-hidden:w1:@1\nx\n".to_vec());
        let unexpected = Err("unexpected local visibility options");
        assert_eq!(hidden_locations(&one("%1"), &extra), unexpected);
        let none = |_: &[String]| -> Option<Vec<u8>> { panic!("no tmux call without rows") };
        assert_eq!(hidden_locations(&[], &none), Ok(HashSet::new()));
    }

    #[test]
    fn web_view_does_not_change_cached_scope() {
        let mission = obj(&[("status", s("needs-decision"))]);
        let board = obj(&[
            ("project", s("a")),
            ("missions", Value::Array(vec![mission])),
        ]);
        let projects = obj(&[
            ("view", s("projects")),
            ("projects", Value::Array(vec![board])),
        ]);
        let start = obj(&[("project", s("b")), ("missions", Value::Array(vec![]))]);
        let current_projects = Value::Array(vec![start]);
        let current = obj(&[("projects", current_projects.clone())]);
        let before = projects.clone();
        let result = web_view("current", "", &[projects.clone(), current], 42.9, false);
        assert_eq!(get(&result, "projects"), Some(&current_projects));
        let index = compact(get(&result, "project_index").unwrap());
        assert_eq!(index, r#"[{"active":1,"needs_you":1,"project":"a"}]"#);
        assert_eq!(get(&result, "snapshot_time"), Some(&num(42)));
        assert_eq!(get(&result, "start_project"), Some(&s("b")));
        assert_eq!(projects, before);
        let empty = obj(&[("projects", Value::Array(vec![]))]);
        let named = web_view("project", "a", &[projects, empty], 1.0, true);
        assert_eq!(get(&named, "known"), Some(&Value::Bool(true)));
        assert_eq!(get(&named, "view"), Some(&s("project")));
        assert_eq!(get(&named, "start_project"), Some(&s("")));
    }

    #[test]
    fn attention_skips_agents_already_counted_in_crew() {
        let agent = |name: &str, status: &str, mission: &str| {
            obj(&[
                ("name", s(name)),
                ("status", s(status)),
                ("board_mission", s(mission)),
            ])
        };
        let crew = Value::Array(vec![agent("w", "needs you", "")]);
        let children = Value::Array(vec![
            agent("p", "permission", ""),
            agent("q", "needs you", "M2"),
        ]);
        let top = obj(&[
            ("name", s("w")),
            ("status", s("needs you")),
            ("children", children),
        ]);
        let missions = vec![
            obj(&[("id", s("M1")), ("crew", crew)]),
            obj(&[("id", s("M2"))]),
        ];
        let project = obj(&[
            ("missions", Value::Array(missions)),
            ("agents", Value::Array(vec![top])),
        ]);
        // M1 by its crew, M2 by its board agent q, plus the loose p.
        assert_eq!(attention_count(&project), 3);
    }

    #[test]
    fn report_docs_and_log_documents() {
        let dir = scratch("reports");
        let state = dir.join("state");
        fs::create_dir_all(state.join("x/messages")).unwrap();
        fs::write(state.join("x/messages/r0123456789ab.txt"), "").unwrap();
        let body = "id=M5\ntitle=t\nowner=o\nstatus=active\ncreated=1\nupdated=1\ndoc=a.md\ndoc-root=worktree:a.md\n";
        fs::write(dir.join("M5.mission"), body).unwrap();
        let report = r#"{"summary": 1e16, "report": "r0123456789ab", "time": 3, "expires": "0099999999999"}"#;
        let progress = "see `docs/x y.md` and plan.md.txt or b.mdx c.md";
        fs::write(
            dir.join("M5.log"),
            format!("3\tw\treport\t{report}\n4\tw\tprogress\t{progress}\n"),
        )
        .unwrap();
        let (rows, _) = records(&dir, "/r", &state, true, b"x", 10, &NoGit);
        let m = &rows[0];
        assert_eq!(text(get(m, "latest")), progress);
        assert_eq!(get(m, "helper_limit"), Some(&num(5)));
        assert_eq!(text(get(&items(get(m, "entries"))[0], "text")), "1e+16");
        let want = concat!(
            r#"[{"path":"a.md","root":"worktree","source":"set"},"#,
            r#"{"path":"docs/x y.md","root":"repo","source":"log"},"#,
            r#"{"path":"plan.md","root":"repo","source":"log"},"#,
            r#"{"path":"c.md","root":"repo","source":"log"},"#,
            r#"{"expires":99999999999,"report":"r0123456789ab","source":"report","summary":1e+16,"time":3}]"#
        );
        assert_eq!(compact(get(m, "docs").unwrap()), want);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn python_scalars() {
        let cases = [
            ("1e16", "1e+16"),
            ("1e15", "1000000000000000.0"),
            ("0.0001", "0.0001"),
            ("1e-5", "1e-05"),
            ("-0.0", "-0.0"),
            ("2.50", "2.5"),
            ("1E400", "inf"),
            ("-0", "0"),
            ("-12", "-12"),
            ("1.5e-7", "1.5e-07"),
            ("-1034243636303790.25", "-1034243636303790.2"),
        ];
        for (token, want) in cases {
            assert_eq!(py_number(token), want, "{token}");
        }
        assert_eq!(clean("a\0\0b\0\u{ff}\t"), "a b\0\u{ff} ");
        assert_eq!(parse_limit(b"12\nx"), "12");
        assert_eq!(parse_limit(b"012"), "5");
    }

    #[test]
    fn launch_model() {
        let b64 = |raw: &[u8]| {
            const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut out = String::new();
            for chunk in raw.chunks(3) {
                let n = chunk
                    .iter()
                    .enumerate()
                    .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
                for i in 0..4 {
                    let c = A[(n >> (18 - 6 * i) & 63) as usize] as char;
                    out.push(if i <= chunk.len() { c } else { '=' });
                }
            }
            out
        };
        assert_eq!(model(&b64(b"claude\0--model\0opus\0--model=\0\0")), "opus");
        assert_eq!(model(&b64(b"codex\0--model=gpt\tx\0--model")), "gpt x");
        assert_eq!(model(&b64(b"x\0--model\0\xff")), "\0\u{ff}");
        assert_eq!(model(""), "default");
        assert_eq!(model("é"), "default");
        assert_eq!(model("QQ="), "default");
        assert_eq!(b64decode("Q Q = = QUI="), Some(b"A".to_vec()));
        assert_eq!(b64decode("-_QUI=x"), Some(b"AB".to_vec()));
        assert_eq!(b64decode("Q"), None);
    }

    #[test]
    fn row_status() {
        let cells = |perm, state, waiting, tracked| {
            row(&[(4, perm), (5, state), (12, waiting), (22, tracked)])
        };
        assert_eq!(status(&cells("1", "idle", "1", "1"), true), "permission");
        assert_eq!(
            status(&cells("-", "idle", "1", "1"), true),
            "message waiting"
        );
        assert_eq!(status(&cells("-", "idle", "-", "0"), true), "-");
        assert_eq!(
            status(&cells("-", "needs_you", "-", "1"), true),
            "needs you"
        );
        assert_eq!(status(&cells("-", "-", "-", "1"), true), "-");
        assert_eq!(status(&cells("-", "-", "-", "1"), false), "working");
        assert_eq!(tsv(&[&"a", &3]), "a\t3");
        let format = projection();
        assert!(
            format.starts_with("P\t#{pane_id}\t") && format.ends_with("\t#{@role}\t#{@mission}")
        );
    }
}
