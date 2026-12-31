//! Old formats to the 4.0 ones, for S8b's migrate. Nothing here touches
//! disk: a key=value record becomes one JSON object of strings. Bytes that
//! are no UTF-8 become U+FFFD, and the key is named in the report.
use ta_core::{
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
    let mut lossy = Vec::new();
    let mut value = Map::new();
    for (k, v) in kv::fields(raw) {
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
    let Converted { value, lossy } = kv_record(raw);
    let mut bytes = ta_core::json::dumps(&Value::Object(value)).into_bytes();
    bytes.push(b'\n');
    Converted {
        value: bytes,
        lossy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
