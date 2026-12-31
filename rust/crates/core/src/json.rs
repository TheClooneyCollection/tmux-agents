//! JSON through serde_json: one compact, UTF-8, sorted-key form for every
//! record and output (4.0 output policy).
pub use serde_json::{Map, Number, Value};

/// A record, or None when it is malformed (serde_json limits nesting).
pub fn parse(input: &str) -> Option<Value> {
    serde_json::from_str(input).ok()
}

/// A number from its decimal text; text that is no JSON number stays a string.
pub fn number(text: impl std::fmt::Display) -> Value {
    let text = text.to_string();
    serde_json::from_str::<Number>(&text).map_or(Value::String(text), Value::Number)
}

/// A string's text or a number's decimal text; none for other values.
pub fn text(v: &Value) -> Option<std::borrow::Cow<'_, str>> {
    match v {
        Value::String(s) => Some(s.as_str().into()),
        Value::Number(n) => Some(n.to_string().into()),
        _ => None,
    }
}

/// An object from its fields; a repeated key keeps the last value.
pub fn object(fields: impl IntoIterator<Item = (String, Value)>) -> Value {
    Value::Object(fields.into_iter().collect())
}

pub fn dumps(value: &Value) -> String {
    value.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_sorted_utf8() {
        let value = parse(r#"{"z": ["\u00e9\t", true, null, -12], "a": {"z": false, "b": []}}"#);
        assert_eq!(
            dumps(&value.unwrap()),
            r#"{"a":{"b":[],"z":false},"z":["é\t",true,null,-12]}"#
        );
        assert_eq!(dumps(&parse(r#"{"k":1,"k":2}"#).unwrap()), r#"{"k":2}"#);
        for invalid in [
            "[1,]",
            "null 0",
            "01",
            "1.",
            "1e",
            r#""\udc00""#,
            "\"\n\"",
            "{",
        ] {
            assert_eq!(parse(invalid), None);
        }
    }
}
