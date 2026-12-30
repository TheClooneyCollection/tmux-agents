//! Python `str()`, `repr()` and json.dumps forms of parsed JSON scalars.
use super::value::{digits, int, num, Int};
use crate::json::Value;

/// Python `repr(float)`.
fn py_float(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x < 0.0 { "-inf" } else { "inf" }.into();
    }
    let mut e = format!("{x:e}");
    // Shortest output can pick either side of an exact 17-digit tie; Python
    // takes the correctly rounded digits there.
    if e.bytes()
        .take_while(|b| *b != b'e')
        .filter(u8::is_ascii_digit)
        .count()
        == 17
    {
        e = format!("{x:.16e}");
    }
    let (mantissa, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let sign = if mantissa.starts_with('-') { "-" } else { "" };
    let d: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let d = match d.trim_end_matches('0') {
        "" => "0".to_owned(),
        trimmed => trimmed.to_owned(),
    };
    let point = exp + 1;
    if point > -4 && point <= 16 {
        let len = d.len() as i32;
        if point <= 0 {
            format!("{sign}0.{}{d}", "0".repeat(-point as usize))
        } else if point >= len {
            format!("{sign}{d}{}.0", "0".repeat((point - len) as usize))
        } else {
            let (a, b) = d.split_at(point as usize);
            format!("{sign}{a}.{b}")
        }
    } else {
        let rest = if d.len() > 1 {
            format!(".{}", &d[1..])
        } else {
            String::new()
        };
        let esign = if exp < 0 { '-' } else { '+' };
        format!("{sign}{}{rest}e{esign}{:02}", &d[..1], exp.abs())
    }
}

fn float_token(t: &str) -> bool {
    t.contains(['.', 'e', 'E'])
}

/// Python `str()` of a number json.loads returned.
pub(super) fn py_number(t: &str) -> String {
    if float_token(t) {
        return py_float(t.parse().unwrap_or_default());
    }
    let (negative, rest) = t.strip_prefix('-').map_or((false, t), |r| (true, r));
    let magnitude = int(rest).1;
    if negative && magnitude != "0" {
        format!("-{magnitude}")
    } else {
        magnitude
    }
}

/// Python `str()` of a scalar json.loads returned; none for containers.
pub(super) fn py_str(v: Option<&Value>) -> Option<String> {
    Some(match v? {
        Value::String(t) => t.clone(),
        Value::Number(t) => py_number(t),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        _ => return None,
    })
}

/// json.dumps form of a number json.loads returned.
pub(super) fn json_number(t: &str) -> Value {
    if float_token(t) {
        let x: f64 = t.parse().unwrap_or_default();
        if x.is_infinite() {
            return num(if x < 0.0 { "-Infinity" } else { "Infinity" });
        }
    }
    num(py_number(t))
}

/// `int(str(v))` when `str(v)` is all ASCII digits.
pub(super) fn digit_int(v: Option<&Value>) -> Option<Int> {
    py_str(v).filter(|t| digits(t)).map(|t| int(&t))
}
