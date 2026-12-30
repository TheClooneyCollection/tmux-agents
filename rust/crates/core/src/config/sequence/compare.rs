//! Compare config rows with live main sequence windows.
use super::super::projects::{quote, short, Bytes, Project};
use super::diff::Window;
use super::{fallback, number, object, string, strings};
use crate::json::Value;

pub(super) struct Difference<'a> {
    pub(super) name: &'a [u8],
    pub(super) directory: &'a [u8],
    config: Option<(usize, &'a Project)>,
    pub(super) live: Option<&'a Window>,
    pub(super) issues: Vec<Bytes>,
    pub(super) notes: Vec<Bytes>,
    pub(super) hint: Option<Bytes>,
}
impl Difference<'_> {
    pub(super) fn json(&self) -> Value {
        let config = self.config.map_or(Value::Null, |(_, c)| {
            object([
                ("name", string(&c.name)),
                ("dir", string(&c.directory)),
                ("shell", number(c.shell as usize)),
                ("command", string(&c.command)),
                ("resume", string(&c.resume)),
            ])
        });
        let live = self.live.map_or(Value::Null, |w| {
            object([
                ("name", string(&w.name)),
                ("dir", string(&w.dir)),
                ("index", number(w.index)),
                ("position", number(w.position)),
                ("main_count", number(w.mains)),
                ("resume", string(&w.rec.id)),
                ("turns", string(&w.rec.turns)),
                ("record", number(w.rec.record as usize)),
                ("command", string(&w.command)),
            ])
        });
        object([
            ("name", string(self.name)),
            ("directory", string(self.directory)),
            (
                "config_position",
                self.config.map_or(Value::Null, |(i, _)| number(i)),
            ),
            ("index", self.live.map_or(Value::Null, |w| number(w.index))),
            ("live", live),
            ("config", config),
            ("match", Value::Bool(self.issues.is_empty())),
            ("issues", strings(&self.issues)),
            ("notes", strings(&self.notes)),
            (
                "hint",
                self.hint.as_ref().map_or(Value::Null, |h| string(h)),
            ),
        ])
    }
}
fn mismatch(field: &[u8], config: &[u8], live: &[u8]) -> Bytes {
    [field, b": config ", config, b", live ", live].concat()
}
fn compare<'a>(
    c: &'a Project,
    position: usize,
    live: Option<&'a Window>,
    home: &[u8],
) -> Difference<'a> {
    let mut d = Difference {
        name: &c.name,
        directory: &c.directory,
        config: Some((position, c)),
        live,
        issues: vec![],
        notes: vec![],
        hint: None,
    };
    let Some(w) = live else {
        d.issues.push(b"missing live window".to_vec());
        return d;
    };
    if position != w.position {
        d.issues
            .push(format!("order: config {position}, live {}", w.position).into_bytes());
    }
    if c.name != w.name {
        d.issues.push(mismatch(b"name", &c.name, &w.name));
    }
    if c.directory != w.dir {
        d.issues.push(mismatch(
            b"directory",
            &short(&c.directory, home),
            &short(&w.dir, home),
        ));
    }
    if c.shell {
        compare_plain(&mut d, c, w);
    } else {
        compare_main(&mut d, c, w);
    }
    d
}
fn compare_plain(d: &mut Difference<'_>, c: &Project, w: &Window) {
    d.notes.push(if c.command.is_empty() {
        b"shell".to_vec()
    } else {
        [b"command=".as_slice(), &c.command].concat()
    });
    if !c.resume.is_empty() {
        d.notes.push(b"resume ignored (plain window)".to_vec());
    }
    if w.mains > 0 {
        d.issues
            .push(b"role: config plain window, live main".to_vec());
    }
    if c.command != w.command {
        d.issues.push(mismatch(
            b"command",
            fallback(&c.command, b"none"),
            fallback(&w.command, b"unknown"),
        ));
    }
}
fn compare_main(d: &mut Difference<'_>, c: &Project, w: &Window) {
    if w.mains == 0 {
        d.issues
            .push(b"role=main missing (shell/command window)".to_vec());
    }
    if w.mains > 1 {
        d.issues.push(b"multiple live main agents".to_vec());
    }
    let id = &w.rec.id;
    if !id.is_empty() && c.resume == *id {
        d.notes.push(b"resume ok".to_vec());
        return;
    }
    d.issues.push(mismatch(
        b"resume",
        fallback(&c.resume, b"none"),
        fallback(id, unknown_resume(w)),
    ));
    if !id.is_empty() {
        d.hint = Some(
            [
                b"tmux-agents main-sequence set ".as_slice(),
                &quote(&c.name),
                b" resume=",
                &quote(id),
            ]
            .concat(),
        );
    }
}
fn unknown_resume(w: &Window) -> &'static [u8] {
    if w.mains == 0 {
        b"unknown (no main)"
    } else if !w.rec.record {
        b"unknown (no record)"
    } else if w.rec.turns == b"0" {
        b"unknown (no turn yet)"
    } else {
        b"unknown (record has no id)"
    }
}
pub(super) fn differences<'a>(
    rows: &'a [Project],
    live: &'a [Window],
    home: &[u8],
) -> Vec<Difference<'a>> {
    let mut remaining: Vec<_> = live.iter().collect();
    let mut results = vec![];
    for (i, c) in rows.iter().enumerate() {
        let found = remaining.iter().position(|w| w.name == c.name).or_else(|| {
            let mut same = remaining
                .iter()
                .enumerate()
                .filter(|(_, w)| w.dir == c.directory);
            let (idx, w) = same.next()?;
            (same.next().is_none() && !rows.iter().any(|r| r.name == w.name)).then_some(idx)
        });
        results.push(compare(
            c,
            i + 1,
            found.map(|idx| remaining.remove(idx)),
            home,
        ));
    }
    for w in remaining {
        results.push(Difference {
            name: &w.name,
            directory: &w.dir,
            config: None,
            live: Some(w),
            issues: vec![b"not in config".to_vec()],
            notes: vec![],
            hint: None,
        });
    }
    results.sort_by_key(|d| d.live.map_or(1_000_000_000_000u64, |w| w.index as u64));
    results
}
