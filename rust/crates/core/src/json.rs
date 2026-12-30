use std::fmt::Write;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Null,
    Bool(bool),
    // Keep numeric tokens lossless, including integers wider than u64.
    Number(String),
    String(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// json.dumps(value)
    Default,
    /// Config and board: sorted keys, UTF-8, no spaces.
    Compact,
}

pub fn dumps(value: &Value, style: Style) -> String {
    let mut out = String::new();
    encode(value, style, &mut out);
    out
}

fn quoted(value: &str, style: Style, out: &mut String) {
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' || (style == Style::Default && c >= '\x7f') => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    write!(out, "\\u{unit:04x}").unwrap();
                }
            }
            _ => out.push(c),
        }
    }
    out.push('"');
}

fn encode(value: &Value, style: Style, out: &mut String) {
    let (comma, colon) = match style {
        Style::Default => (", ", ": "),
        Style::Compact => (",", ":"),
    };
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(n),
        Value::String(s) => quoted(s, style, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(comma);
                }
                encode(item, style, out);
            }
            out.push(']');
        }
        Value::Object(fields) => {
            let mut entries: Vec<_> = fields.iter().collect();
            if style == Style::Compact {
                entries.sort_by_key(|(k, _)| k);
            }
            out.push('{');
            for (i, (key, item)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.push_str(comma);
                }
                quoted(key, style, out);
                out.push_str(colon);
                encode(item, style, out);
            }
            out.push('}');
        }
    }
}

/// Reject malformed records and limit recursion on untrusted inputs.
pub fn parse(input: &str) -> Option<Value> {
    let mut p = Parser(input);
    let value = p.value(128)?;
    p.space();
    p.0.is_empty().then_some(value)
}

struct Parser<'a>(&'a str);

impl Parser<'_> {
    fn space(&mut self) {
        self.0 = self.0.trim_start_matches([' ', '\t', '\n', '\r']);
    }

    fn take(&mut self, token: &str) -> bool {
        if let Some(rest) = self.0.strip_prefix(token) {
            self.0 = rest;
            true
        } else {
            false
        }
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        let next = depth.checked_sub(1)?;
        self.space();
        if self.take("null") {
            return Some(Value::Null);
        }
        if self.take("true") {
            return Some(Value::Bool(true));
        }
        if self.take("false") {
            return Some(Value::Bool(false));
        }
        if self.take("[") {
            return self.array(next);
        }
        if self.take("{") {
            return self.object(next);
        }
        if self.0.starts_with('"') {
            return self.string().map(Value::String);
        }
        self.number()
    }

    /// The rest of an array after its `[`.
    fn array(&mut self, next: usize) -> Option<Value> {
        let mut items = Vec::new();
        self.space();
        if !self.take("]") {
            loop {
                items.push(self.value(next)?);
                self.space();
                if self.take("]") {
                    break;
                }
                self.take(",").then_some(())?;
            }
        }
        Some(Value::Array(items))
    }

    /// The rest of an object after its `{`. A repeated key keeps its first
    /// position and its last value.
    fn object(&mut self, next: usize) -> Option<Value> {
        let mut fields: Vec<(String, Value)> = Vec::new();
        self.space();
        if !self.take("}") {
            loop {
                self.space();
                let key = self.string()?;
                self.space();
                self.take(":").then_some(())?;
                let value = self.value(next)?;
                if let Some(entry) = fields.iter_mut().find(|entry| entry.0 == key) {
                    entry.1 = value;
                } else {
                    fields.push((key, value));
                }
                self.space();
                if self.take("}") {
                    break;
                }
                self.take(",").then_some(())?;
            }
        }
        Some(Value::Object(fields))
    }

    /// A JSON number, kept as its source text.
    fn number(&mut self) -> Option<Value> {
        let start = self.0;
        self.take("-");
        if !self.take("0") {
            self.digits()?;
        }
        if self.take(".") {
            self.digits()?;
        }
        if self.take("e") || self.take("E") {
            if !self.take("-") {
                self.take("+");
            }
            self.digits()?;
        }
        Some(Value::Number(start[..start.len() - self.0.len()].into()))
    }

    fn digits(&mut self) -> Option<()> {
        let len = self.0.len();
        self.0 = self.0.trim_start_matches(|c: char| c.is_ascii_digit());
        (self.0.len() < len).then_some(())
    }

    fn pop(&mut self) -> Option<char> {
        let mut chars = self.0.chars();
        let c = chars.next()?;
        self.0 = chars.as_str();
        Some(c)
    }

    fn hex(&mut self) -> Option<u16> {
        let mut n = 0;
        for _ in 0..4 {
            n = n * 16 + self.pop()?.to_digit(16)? as u16;
        }
        Some(n)
    }

    fn string(&mut self) -> Option<String> {
        self.take("\"").then_some(())?;
        let mut out = String::new();
        loop {
            out.push(match self.pop()? {
                '"' => return Some(out),
                '\\' => match self.pop()? {
                    c @ ('"' | '/' | '\\') => c,
                    'b' => '\x08',
                    'f' => '\x0c',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'u' => {
                        let first = self.hex()?;
                        if (0xd800..=0xdbff).contains(&first) {
                            self.take("\\u").then_some(())?;
                            char::decode_utf16([first, self.hex()?]).next()?.ok()?
                        } else {
                            char::from_u32(first.into())?
                        }
                    }
                    _ => return None,
                },
                c if c < ' ' => return None,
                c => c,
            });
        }
    }
}

#[test]
fn python_bytes() {
    let default = r#"{"z": ["\u00e9\ud83e\udd80\t\n\r\b\f\u0000\u001b\u007f\u0085\"\\", true, null, -12], "a": {"z": false, "b": []}}"#;
    let compact = concat!(
        r#"{"a":{"b":[],"z":false},"z":["é🦀\t\n\r\b\f\u0000\u001b"#,
        "\x7f\u{85}",
        r#"\"\\",true,null,-12]}"#
    );
    let value = parse(default).unwrap();
    assert_eq!(dumps(&value, Style::Default), default);
    assert_eq!(dumps(&value, Style::Compact), compact);
    assert_eq!(dumps(&parse(compact).unwrap(), Style::Compact), compact);
}

#[test]
fn record_syntax() {
    assert_eq!(
        dumps(
            &parse(r#" {"k":1,"x":-0.1e+2,"k":2} "#).unwrap(),
            Style::Default
        ),
        r#"{"k": 2, "x": -0.1e+2}"#
    );
    for invalid in [
        "[1,]",
        "null 0",
        "01",
        "1.",
        "1e",
        r#""\ud800\u0000""#,
        r#""\udc00""#,
        "\"\n\"",
        "{",
    ] {
        assert_eq!(parse(invalid), None);
    }
}
