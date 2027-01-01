//! Record names, JSON fields and the time formats notes use.
use std::{fs, path::Path};
use ta_core::json::{self, Value};

/// A Unix time as a JSON number: whole seconds as an integer, otherwise the
/// shortest decimal that reads back the same.
pub fn time_value(at: f64) -> Value {
    if at.fract() == 0.0 && (0.0..9e15).contains(&at) {
        return Value::from(at as u64);
    }
    json::Number::from_f64(at).map_or(Value::from(0), Value::Number)
}

/// [`time_value`] as text.
pub fn time_text(at: f64) -> String {
    time_value(at).to_string()
}

/// `$(date '+%F %T')` in local time.
pub fn stamp() -> String {
    let mut buf = [0u8; 64];
    // SAFETY: time(NULL) and localtime_r write only into the locals given,
    // and strftime writes at most buf.len() bytes into buf.
    let len = unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        libc::strftime(buf.as_mut_ptr().cast(), buf.len(), c"%F %T".as_ptr(), &tm)
    };
    String::from_utf8_lossy(&buf[..len]).into_owned()
}

/// Local `HH:MM` of a Unix time, truncated to the minute.
pub fn clock(at: f64) -> String {
    let time = at as libc::time_t;
    // SAFETY: tm is plain data that localtime_r fills from a valid time_t.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers refer to live locals for the whole call.
    if unsafe { libc::localtime_r(&time, &mut tm) }.is_null() {
        return "00:00".into();
    }
    format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
}

/// ASCII digits, with one `.digits` fraction when `fraction`.
pub(super) fn digits(text: &str, fraction: bool) -> bool {
    let (whole, part) = match text.split_once('.') {
        Some((whole, part)) if fraction => (whole, Some(part)),
        _ => (text, None),
    };
    let all = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    all(whole) && part.is_none_or(all)
}
pub(super) fn numify(text: &str) -> f64 {
    text.trim().parse().unwrap_or_default()
}
pub(super) fn hex_id(text: &str) -> bool {
    let hex = text.strip_prefix('m').unwrap_or_default();
    !hex.is_empty() && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
/// `^(?:[0-9]{20}-)?m[0-9a-f]+\.json$`
pub(super) fn record_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".json") else {
        return false;
    };
    match stem.split_at_checked(21) {
        Some((prefix, rest)) if prefix.ends_with('-') && digits(&prefix[..20], false) => {
            hex_id(rest) || hex_id(stem)
        }
        _ => hex_id(stem),
    }
}

#[derive(Clone, Debug)]
pub struct Note {
    pub id: u64,
    pub message_id: String,
    pub at: f64,
    pub from_name: String,
    pub text: String,
}

fn field<'a>(fields: &'a json::Map<String, Value>, key: &str) -> Option<&'a Value> {
    fields.get(key)
}
fn number(value: Option<&Value>) -> f64 {
    value.and_then(json::text).map_or(0.0, |t| numify(&t))
}
fn count(value: Option<&Value>) -> u64 {
    match value {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
        Some(Value::String(t)) => t.trim().parse().unwrap_or(0),
        _ => 0,
    }
}
fn string(value: Option<&Value>) -> String {
    value.and_then(json::text).unwrap_or_default().into_owned()
}
pub(super) fn parse_note(raw: &[u8]) -> Option<Note> {
    let Value::Object(fields) = json::parse(std::str::from_utf8(raw).ok()?)? else {
        return None;
    };
    let at = field(&fields, "at").filter(|v| **v != Value::Null)?;
    Some(Note {
        at: number(Some(at)),
        id: count(field(&fields, "id")),
        message_id: string(field(&fields, "message_id")),
        from_name: string(field(&fields, "from_name")),
        text: string(field(&fields, "text")),
    })
}

/// The statusline fast path: count record names above the cursor, no JSON.
pub fn fast_count(dir: &Path) -> usize {
    if !dir.is_dir() {
        return 0;
    }
    let path = dir.join(".cursor");
    let raw = if path.is_file() {
        fs::read(&path).unwrap_or_default()
    } else {
        Vec::new()
    };
    let line = raw.split(|&b| b == b'\n').next().unwrap_or_default();
    let line: Vec<u8> = line.iter().copied().filter(|&b| b != 0).collect();
    let cursor = match std::str::from_utf8(&line) {
        Ok(text) if digits(text, false) => text,
        _ => "0",
    };
    if cursor.len() > 20 {
        return 0;
    }
    let padded = format!("{cursor:0>20}");
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let fresh = |name: &str| {
        let prefix = name.split('-').next().unwrap_or_default();
        name.len() > 21 && prefix.len() == 20 && record_name(name) && prefix > padded.as_str()
    };
    let names = entries
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok());
    names
        .filter(|name| !name.starts_with('.') && fresh(name))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(time_text(0.0), "0");
        assert_eq!(time_text(3.0), "3");
        assert_eq!(time_text(1767012345.678912), "1767012345.678912");
        assert_eq!(time_text(1234.10), "1234.1");
        assert_eq!(time_text(-1.0), "-1.0");
    }

    #[test]
    fn names_and_digits() {
        assert!(record_name("00000000000000000001-m0a.json"));
        assert!(record_name("m0a.json"));
        assert!(!record_name("00000000000000000001-mff.json.123"));
        assert!(!record_name("00000000000000000001-no-token.json"));
        assert!(!record_name("invalid.json"));
        assert!(!record_name("0000000000000000001-m0a.json"));
        assert!(digits("12", false) && digits("1.5", true) && !digits("1.5", false));
        assert!(!digits("12\n", false));
        assert!(!digits("", false) && !digits("1.", true) && !digits("-1", false));
        assert!(parse_note(br#"{"id":1}"#).is_none());
        assert!(parse_note(br#"{"at":null}"#).is_none());
        assert!(parse_note(b"[1]").is_none());
        let note = parse_note(br#"{"at":"5","id":2,"from_name":"x","text":"t"}"#).unwrap();
        assert_eq!((note.at, note.id, note.message_id.as_str()), (5.0, 2, ""));
    }

    #[test]
    fn fast_count_reads_cursor_line() {
        let dir = std::env::temp_dir().join(format!("ta-notes-fast-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(fast_count(&dir), 0);
        fs::create_dir_all(dir.join("00000000000000000009-mff.json")).unwrap();
        for name in [
            "00000000000000000001-m1.json",
            "00000000000000000002-m2.json",
            "m3.json",
            "x.json",
        ] {
            fs::write(dir.join(name), "{}").unwrap();
        }
        assert_eq!(fast_count(&dir), 2);
        fs::write(dir.join(".cursor"), "1\ntrailing").unwrap();
        assert_eq!(fast_count(&dir), 1);
        fs::write(dir.join(".cursor"), "junk").unwrap();
        assert_eq!(fast_count(&dir), 2);
        fs::write(dir.join(".cursor"), "1".repeat(21)).unwrap();
        assert_eq!(fast_count(&dir), 0);
        fs::remove_dir_all(dir).unwrap();
    }
}
