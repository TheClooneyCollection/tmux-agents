pub fn clean(value: &str) -> String {
    value.replace(['\t', '\n', '\r'], " ")
}

pub fn row(parts: &[&str]) -> String {
    parts
        .iter()
        .map(|s| clean(s))
        .collect::<Vec<_>>()
        .join("\t")
}

/// Consume known raw fields before splitting, since they may contain tabs.
pub fn clean_projection(fmt: &str, mut view: &str, raw: &[(&str, &str)]) -> String {
    let mut columns = Vec::new();
    for expr in fmt.split('\t') {
        if let Some((value, rest)) = raw
            .iter()
            .find(|&&(key, _)| key == expr)
            .and_then(|&(_, v)| view.strip_prefix(v).map(|rest| (v, rest)))
        {
            columns.push(clean(value));
            view = rest.chars().next().map_or("", |c| &rest[c.len_utf8()..]);
        } else {
            let (value, rest) = view.split_once('\t').unwrap_or((view, ""));
            columns.push(clean(value));
            view = rest;
        }
    }
    columns.join("\t")
}

#[test]
fn core_fields() {
    assert_eq!(
        row(&["é🦀\t\n\r\x08\x0c\0\x1b\x7f\u{85}\"\\", "ok"]),
        "é🦀   \x08\x0c\0\x1b\x7f\u{85}\"\\\tok"
    );
    assert_eq!(
        clean_projection("a\tb\tc", "x\ty\tz\nu\tq", &[("b", "y\tz\nu")]),
        "x\ty z u\tq"
    );
}
