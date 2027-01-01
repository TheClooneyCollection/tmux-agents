use super::*;

#[derive(Default)]
pub struct Options {
    pub detailed: bool,
    pub expanded: String,
    pub log: usize,
    pub all: bool,
    pub cursor: usize,
}

fn yes(m: &Value, k: &str) -> bool {
    get(m, k) == Some(&Value::Bool(true))
}

/// A pane row's board record, under `parent`.
pub(super) fn pane(r: &[String], parent: &str) -> render::Pane {
    let text = |i: usize| encode(&r[i]);
    render::Pane {
        id: text(1),
        name: text(2),
        dead: r[3] == "1",
        perm: text(4),
        state: text(5),
        parent: encode(parent),
        activity: text(8),
        waiting: text(12),
        tracked: r[22] == "1",
        shell: r[23] == "1",
        command_id: text(25),
        command_status: text(27),
    }
}

/// A history line: timed with a numeric time and four fields, report
/// lines shown by their summary; tabs in the text become two spaces.
fn log_line(line: &str) -> render::LogLine {
    let mut parts: Vec<String> = line.splitn(4, '\t').map(String::from).collect();
    if let [_, _, kind, msg] = parts.as_mut_slice() {
        if let Some(meta) = model::metadata(kind, msg) {
            *msg = model::clean(&field(&Value::Object(meta), "summary").replace('\0', "\0\0"));
        }
    }
    let time = &parts[0];
    let timed = parts.len() == 4 && !time.is_empty() && time.bytes().all(|b| b.is_ascii_digit());
    let text = if timed {
        parts[3].clone()
    } else {
        parts.join("\t")
    };
    render::LogLine {
        time: timed.then(|| render::num(time.as_bytes())),
        kind: if timed { encode(&parts[2]) } else { Vec::new() },
        text: encode(&text.replace('\t', "  ")),
    }
}

impl Snapshot {
    /// The terminal board's records for project NAME.
    pub(super) fn frame(&self, name: &str, ms: &[Value], tree: &Tree, opt: &Options) -> Board {
        let mut b = self.base.clone();
        b.project = encode(name);
        b.width = self.width as f64;
        b.missing = ms.is_empty();
        b.root = tree
            .roots
            .iter()
            .map(|(p, id)| (encode(p), encode(id)))
            .collect();
        b.keep.extend(tree.keep.iter().map(|p| encode(p)));
        for (p, u) in &tree.usage {
            let usage = (
                encode(&digits_of(u, "helpers")),
                encode(&digits_of(u, "helper_limit")),
            );
            b.helpers.insert(encode(p), usage);
        }
        for m in ms {
            self.mission(&mut b, name, m, opt);
        }
        b
    }
    fn mission(&self, b: &mut Board, name: &str, m: &Value, opt: &Options) {
        let id = field(m, "id");
        let expanded = opt.expanded.contains(&format!("|{name}/{id}|"));
        let log = items(m, "log");
        let t = |k: &str| encode(&digits_of(m, k));
        b.missions.push(render::Mission {
            id: t("id"),
            title: t("title"),
            owner: t("owner"),
            status: t("status"),
            updated: render::num(&t("updated")),
            latest: t("latest"),
            done: t("done"),
            done_time: render::num(&t("done_time")),
            history_count: log.len(),
            history_open: expanded,
            live: yes(m, "owner_live") || yes(m, "tagged_live"),
            goal: encode(field(m, "goal")),
            filtered: self.excluded.contains(field(m, "owner")),
        });
        let start = if expanded {
            0
        } else {
            log.len().saturating_sub(opt.log)
        };
        let lines = log[start..].iter().map(|l| log_line(text(l)));
        b.logs.entry(encode(id)).or_default().extend(lines);
    }
}

pub fn selection(boards: &[Value], opt: &Options) -> (String, usize) {
    let mut keys = Vec::new();
    for board in boards {
        let ms = items(board, "missions");
        let mut done: Vec<_> = ms.iter().filter(|m| field(m, "status") == "done").collect();
        done.sort_by_key(|m| {
            let time = stamp_of(m, "done_time");
            std::cmp::Reverse(if time.1 == "0" {
                stamp_of(m, "updated")
            } else {
                time
            })
        });
        done.truncate(3);
        for m in ms {
            if opt.all || field(m, "status") != "done" || done.contains(&m) {
                keys.push(format!("{}/{}", field(board, "project"), field(m, "id")));
            }
        }
    }
    (
        keys.get(opt.cursor)
            .or_else(|| keys.first())
            .cloned()
            .unwrap_or_default(),
        keys.len(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_only_counts_three_newest_completed_missions() {
        let missions = ["2", "9", "1", "5"].map(|t| {
            object(&[
                ("id", string(&format!("M{t}"))),
                ("status", string("done")),
                ("done_time", num(0)),
                ("updated", string(t)),
            ])
        });
        let boards = [object(&[
            ("project", string("repo")),
            ("missions", Value::Array(missions.into())),
        ])];
        let mut opt = Options {
            cursor: 2,
            ..Options::default()
        };
        assert_eq!(selection(&boards, &opt), ("repo/M5".into(), 3));
        opt.all = true;
        assert_eq!(selection(&boards, &opt), ("repo/M1".into(), 4));
        opt.cursor = 4;
        assert_eq!(selection(&boards, &opt), ("repo/M2".into(), 4));
    }

    #[test]
    fn expanded_logs_clean_report_summaries_and_keep_invalid_lines() {
        let m = object(&[
            ("id", string("M1")),
            (
                "log",
                Value::Array(vec![
                    string("old"),
                    string("2\tx\treport\t{\"summary\":\"a\\tb\"}"),
                    string("x\ty\tz"),
                ]),
            ),
        ]);
        let mut b = Board::default();
        let opt = Options {
            expanded: "|repo/M1|".into(),
            ..Options::default()
        };
        Snapshot::default().mission(&mut b, "repo", &m, &opt);
        let logs: Vec<_> = b.logs[&b"M1".to_vec()]
            .iter()
            .map(|l| {
                (
                    l.time,
                    String::from_utf8(l.kind.clone()).unwrap(),
                    String::from_utf8(l.text.clone()).unwrap(),
                )
            })
            .collect();
        let want = [
            (None, "", "old"),
            (Some(2.0), "report", "a b"),
            (None, "", "x  y  z"),
        ]
        .map(|(t, k, x)| (t, k.to_string(), x.to_string()));
        assert_eq!(logs, want);
        assert!(b.missions[0].history_open && b.missions[0].history_count == 3);
    }
}
