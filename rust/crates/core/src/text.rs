/// Board display cleaning includes DEL but leaves C1 controls alone.
pub fn clean(value: &str) -> String {
    value.replace(|c: char| c.is_ascii_control(), " ")
}

pub fn number(value: &str) -> u64 {
    if value.bytes().all(|b| b.is_ascii_digit()) {
        value.parse().unwrap_or_default()
    } else {
        0
    }
}

pub fn quote(value: &str) -> String {
    if !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_~./=:-".contains(&b))
    {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

#[test]
fn board_and_config() {
    assert_eq!(
        clean("é🦀\t\n\r\x08\x0c\0\x1b\x7f\u{85}\"\\"),
        "é🦀        \u{85}\"\\"
    );
    assert_eq!(number("0012"), 12);
    assert_eq!(number("+12"), 0);
    assert_eq!(quote("o'h"), "'o'\\''h'");
    assert_eq!(quote(""), "''");
    assert_eq!(quote("a_b~./=:-"), "a_b~./=:-");
}
