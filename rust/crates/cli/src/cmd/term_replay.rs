//! Hidden parity driver. Replay resize and timestamped byte chunks, then
//! return a snapshot or one observation of the resulting terminal.
use crate::units::Outcome;
use std::{ffi::OsString, process::ExitCode};
use ta_core::json::{dumps, Style, Value};
use ta_term::emulator::Terminal;

pub fn run(args: &[OsString]) -> Outcome {
    let args: Vec<_> = args
        .iter()
        .map(|s| s.to_str().unwrap_or_default())
        .collect();
    let result = replay(&args)?;
    // Like list-build, the hidden driver also traces the unit it exercised.
    crate::trace::record("term", true);
    println!("{}", dumps(&result, Style::Compact));
    Some(ExitCode::SUCCESS)
}

fn size(s: &str) -> Option<usize> {
    s.parse().ok().filter(|v| (1..=1000).contains(v))
}

fn replay(args: &[&str]) -> Option<Value> {
    let [cols, rows, rest @ ..] = args else {
        return None;
    };
    let mut rest = rest;
    let mut t = Terminal::new(size(cols)?, size(rows)?);
    let mut answer = vec![];
    while let [cmd, a, b, tail @ ..] = rest {
        match *cmd {
            "resize" => t.resize(size(a)?, size(b)?),
            "observe" => {
                let data = b
                    .as_bytes()
                    .chunks(2)
                    .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
                    .collect::<Option<Vec<_>>>()?;
                answer = t.observe(&data, false, a.parse().ok()?);
            }
            _ => break,
        }
        rest = tail;
    }
    Some(match rest {
        ["screen", history, join] => Value::String(t.screen(*history == "1", *join == "1")),
        ["ready", kind] => Value::Bool(t.ready(kind)),
        ["trust", kind] => Value::Bool(t.trust_dialog(kind)),
        ["prompt", glyph, text] => Value::Bool(t.prompt(glyph, text)),
        [] => snapshot(&t, answer),
        _ => return None,
    })
}

fn snapshot(t: &Terminal, answer: Vec<u8>) -> Value {
    let grid = t
        .grid
        .iter()
        .map(|row| {
            Value::Array(
                row.cells
                    .iter()
                    .map(|(s, dim)| Value::Array(vec![Value::String(s.clone()), Value::Bool(*dim)]))
                    .collect(),
            )
        })
        .collect();
    Value::Array(vec![
        Value::Number(t.x.to_string()),
        Value::Number(t.y.to_string()),
        Value::Number(t.sync_until.to_string()),
        Value::Array(grid),
        Value::Array(
            t.history
                .iter()
                .map(|row| Value::String(row.text()))
                .collect(),
        ),
        Value::String(String::from_utf8(answer).unwrap()),
    ])
}
