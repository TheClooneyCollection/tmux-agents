//! Old formats to the 4.0 ones, for S8b's migrate. Nothing here touches
//! disk: a key=value record becomes one JSON object of strings. Bytes that
//! are no UTF-8 become U+FFFD, and the key is named in the report.
use ta_core::{
    config::profiles,
    json::{Map, Value},
    kv,
};

/// A converted value and the keys whose bytes were not UTF-8.
#[derive(Debug, PartialEq)]
pub struct Converted<T> {
    pub value: T,
    pub lossy: Vec<String>,
}

/// A key=value record (first position, last value) as a JSON object.
pub fn kv_record(raw: &[u8]) -> Converted<Map<String, Value>> {
    object(kv::fields(raw))
}

/// A mailbox `.meta` file: like [`kv_record`], but a last line with no
/// newline is dropped, as the readers drop it.
pub fn meta_record(raw: &[u8]) -> Converted<Vec<u8>> {
    let pairs = raw.split_inclusive(|&b| b == b'\n').filter_map(|line| {
        let line = line.strip_suffix(b"\n")?;
        let i = line.iter().position(|&b| b == b'=')?;
        Some((&line[..i], &line[i + 1..]))
    });
    bytes(object(pairs))
}

fn object<'a>(pairs: impl IntoIterator<Item = kv::Field<'a>>) -> Converted<Map<String, Value>> {
    let mut lossy = Vec::new();
    let mut value = Map::new();
    for (k, v) in pairs {
        let key = String::from_utf8_lossy(k).into_owned();
        let text = String::from_utf8_lossy(v).into_owned();
        if std::str::from_utf8(k).is_err() || std::str::from_utf8(v).is_err() {
            lossy.push(key.clone());
        }
        value.insert(key, Value::String(text));
    }
    Converted { value, lossy }
}

/// The record's bytes in the new format.
pub fn kv_record_bytes(raw: &[u8]) -> Converted<Vec<u8>> {
    bytes(kv_record(raw))
}

fn bytes(Converted { value, lossy }: Converted<Map<String, Value>>) -> Converted<Vec<u8>> {
    let mut bytes = ta_core::json::dumps(&Value::Object(value)).into_bytes();
    bytes.push(b'\n');
    Converted {
        value: bytes,
        lossy,
    }
}

/// A mission record as a JSON object: a key seen more than once (`doc`,
/// `doc-root`) becomes an array of its values in file order.
pub fn mission_record(raw: &[u8]) -> Converted<Vec<u8>> {
    let mut lossy = Vec::new();
    let mut map = Map::new();
    for line in kv::lines_of(raw) {
        let Some(i) = line.iter().position(|&b| b == b'=') else {
            continue;
        };
        let key = String::from_utf8_lossy(&line[..i]).into_owned();
        if std::str::from_utf8(line).is_err() {
            lossy.push(key.clone());
        }
        let text = Value::String(String::from_utf8_lossy(&line[i + 1..]).into_owned());
        match map.get_mut(&key) {
            Some(Value::Array(items)) => items.push(text),
            Some(first) => *first = Value::Array(vec![first.take(), text]),
            None => drop(map.insert(key, text)),
        }
    }
    lossy.dedup();
    bytes(Converted { value: map, lossy })
}

/// A TSV log or task file as JSON Lines, each row an array of its columns;
/// the report names rows (from 1) that held bytes that are no UTF-8.
pub fn tsv_rows(raw: &[u8]) -> Converted<Vec<u8>> {
    let (mut value, mut lossy) = (Vec::new(), Vec::new());
    for (n, line) in kv::lines_of(raw).enumerate() {
        let row: Vec<Value> = line
            .split(|&b| b == b'\t')
            .map(|col| Value::String(String::from_utf8_lossy(col).into_owned()))
            .collect();
        if std::str::from_utf8(line).is_err() {
            lossy.push(format!("line {}", n + 1));
        }
        value.extend(ta_core::json::dumps(&Value::Array(row)).into_bytes());
        value.push(b'\n');
    }
    Converted { value, lossy }
}

/// A chain profile's TSV rows as one JSON object of role to
/// `{"agent","args"}`, after the checks every profile read makes (roles
/// canonical, all seven present). Fails with the reader's message.
pub fn profile(raw: &[u8]) -> Result<Converted<Vec<u8>>, String> {
    let rows = profiles::rows(raw).map_err(|e| String::from_utf8_lossy(&e.stderr).into_owned())?;
    let mut lossy = Vec::new();
    let mut map = Map::new();
    for line in kv::lines_of(&rows) {
        let mut fields = line.split(|&b| b == b'\t');
        let mut next = || String::from_utf8_lossy(fields.next().unwrap_or_default()).into_owned();
        let (role, agent, args) = (next(), next(), next());
        if std::str::from_utf8(line).is_err() {
            lossy.push(role.clone());
        }
        map.insert(role, serde_json::json!({ "agent": agent, "args": args }));
    }
    Ok(bytes(Converted { value: map, lossy }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_convert_and_read_back_the_same() {
        let rows: Vec<u8> = profiles::ROLES
            .iter()
            .flat_map(|&r| [r, b"\tcodex\t-m x\n"].concat())
            .collect();
        let out = profile(&rows).unwrap();
        assert!(out.lossy.is_empty());
        let back = profiles::rows(&profiles::old_rows(out.value)).unwrap();
        assert_eq!(back, rows);
        let bad = profile(b"main\tcodex\n").unwrap_err();
        assert!(bad.contains("three tab-separated fields"), "{bad}");
        let odd: Vec<u8> = profiles::ROLES
            .iter()
            .flat_map(|&r| [r, b"\tcodex\t\xff\n"].concat())
            .collect();
        assert_eq!(profile(&odd).unwrap().lossy.len(), 7);
    }

    #[test]
    fn mission_files_convert_and_read_back_the_same() {
        let raw = b"id=M1\ndoc=a.md\nbrief=x=y\ndoc=b.md\n";
        let out = mission_record(raw);
        assert_eq!(
            out.value,
            b"{\"brief\":\"x=y\",\"doc\":[\"a.md\",\"b.md\"],\"id\":\"M1\"}\n"
        );
        assert!(out.lossy.is_empty());
        assert_eq!(mission_record(b"brief=\xff\nbrief=ok\n").lossy, ["brief"]);
        let back = ta_core::mission::format::record(out.value);
        assert_eq!(back, b"brief=x=y\ndoc=a.md\ndoc=b.md\nid=M1\n");
        let log = b"1\tme\tnote\tcaf\xe9\n2\tme\tdone\tok\n";
        let out = tsv_rows(log);
        assert_eq!(out.lossy, ["line 1"]);
        let back = ta_core::mission::format::rows(out.value);
        assert_eq!(
            back,
            "1\tme\tnote\tcaf\u{fffd}\n2\tme\tdone\tok\n".as_bytes()
        );
    }

    #[test]
    fn kv_record_converts_and_reads_back_the_same() {
        let raw = b"name=a=b\nweird\nkind=claude\nname=c\n";
        let out = kv_record_bytes(raw);
        assert_eq!(out.value, b"{\"kind\":\"claude\",\"name\":\"c\"}\n");
        assert!(out.lossy.is_empty());
        let mut old = kv::any_fields(raw);
        old.sort();
        assert_eq!(kv::any_fields(&out.value), old);
    }

    #[test]
    fn kv_record_reports_bytes_that_are_no_utf8() {
        let out = kv_record(b"brief=caf\xe9\nok=1\n");
        assert_eq!(out.lossy, ["brief"]);
        assert_eq!(out.value["brief"], "caf\u{fffd}");
    }
}
