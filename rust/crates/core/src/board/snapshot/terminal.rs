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
fn log_row(id: &str, line: &str) -> String {
    let parts: Vec<_> = line.splitn(4, '\t').collect();
    if let [time, author, kind, msg] = parts.as_slice() {
        if let Some(meta) = model::metadata(kind, msg) {
            let summary =
                model::clean(&field(&Value::Object(meta), "summary").replace('\0', "\0\0"));
            return format!("L\t{id}\t{time}\t{author}\t{kind}\t{summary}");
        }
    }
    format!("L\t{id}\t{line}")
}

impl Snapshot {
    pub(super) fn data(&self, name: &str, ms: &[Value], tree: &Tree, opt: &Options) -> Value {
        let mut rows = Vec::new();
        for (p, id) in &tree.roots {
            rows.push(format!("T\t{p}\t{id}"))
        }
        for p in &tree.keep {
            rows.push(format!("F\t{p}"))
        }
        for (p, u) in &tree.usage {
            rows.push(format!(
                "H\t{p}\t{}\t{}",
                digits_of(u, "helpers"),
                digits_of(u, "helper_limit")
            ));
        }
        for m in ms {
            self.mission(&mut rows, name, m, opt);
        }
        rows.push(format!(
            "B\t{name}\t{}\t{}",
            self.width,
            ms.is_empty() as u8
        ));
        Value::Array(rows.into_iter().map(Value::String).collect())
    }
    fn mission(&self, rows: &mut Vec<String>, name: &str, m: &Value, opt: &Options) {
        let id = field(m, "id");
        let expanded = opt.expanded.contains(&format!("|{name}/{id}|"));
        let log = items(m, "log");
        let fields = [
            "M",
            "id",
            "title",
            "owner",
            "status",
            "updated",
            "created",
            "latest",
            "done",
            "done_time",
        ]
        .map(|k| if k == "M" { k.into() } else { digits_of(m, k) })
        .join("\t");
        let live = yes(m, "owner_live") || yes(m, "tagged_live");
        let excluded = self.excluded.contains(field(m, "owner"));
        rows.push(format!(
            "{fields}\t{}\t{}\t{}\t{}\t{}",
            log.len(),
            expanded as u8,
            live as u8,
            field(m, "goal"),
            excluded as u8
        ));
        let start = if expanded {
            0
        } else {
            log.len().saturating_sub(opt.log)
        };
        rows.extend(log[start..].iter().map(|l| log_row(id, text(l))));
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
                ]),
            ),
        ]);
        let mut rows = Vec::new();
        let opt = Options {
            expanded: "|repo/M1|".into(),
            ..Options::default()
        };
        Snapshot::default().mission(&mut rows, "repo", &m, &opt);
        assert_eq!(&rows[1..], &["L\tM1\told", "L\tM1\t2\tx\treport\ta b"]);
    }
}
