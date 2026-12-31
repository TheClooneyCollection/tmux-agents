//! Agent launch models, parent walks and attention counts.
use super::value::{clean, get, items, text};
use crate::json::Value;
use crate::mission::record::decode;
use std::collections::HashSet;

/// Standard padded base64; anything else is none.
pub(super) fn b64decode(encoded: &str) -> Option<Vec<u8>> {
    let sextet = |b: u8| match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let bytes = encoded.as_bytes();
    if bytes.len() % 4 != 0 {
        return None;
    }
    let body = bytes
        .strip_suffix(b"==")
        .or_else(|| bytes.strip_suffix(b"="))
        .unwrap_or(bytes);
    let mut bits: u32 = 0;
    let mut out = Vec::new();
    for (i, &b) in body.iter().enumerate() {
        bits = bits << 6 | u32::from(sextet(b)?);
        if i % 4 == 3 {
            out.extend_from_slice(&bits.to_be_bytes()[1..]);
            bits = 0;
        }
    }
    match body.len() % 4 {
        0 => {}
        2 => out.push((bits >> 4) as u8),
        3 => out.extend_from_slice(&((bits >> 2) as u16).to_be_bytes()),
        _ => return None,
    }
    Some(out)
}

/// The `--model` value in base64 NUL-separated launch arguments.
pub fn model(encoded: &str) -> String {
    let Some(raw) = b64decode(encoded) else {
        return "default".into();
    };
    let end = raw.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
    let args: Vec<String> = raw[..end].split(|b| *b == 0).map(decode).collect();
    let mut value = "default".to_owned();
    for (i, arg) in args.iter().enumerate() {
        if arg == "--model" && i + 1 < args.len() {
            value = args[i + 1].clone();
        } else if let Some(v) = arg.strip_prefix("--model=").filter(|v| !v.is_empty()) {
            value = v.to_owned();
        }
    }
    clean(&value)
}

/// The pane and its ancestors, stopping at an unknown pane or a cycle.
/// `parent` is none for a pane that is not an agent.
pub fn walk<'a>(pane: &'a str, parent: impl Fn(&str) -> Option<&'a str>) -> Vec<&'a str> {
    let mut seen = HashSet::new();
    let mut chain = Vec::new();
    let mut pane = pane;
    while let Some(next) = parent(pane) {
        if !seen.insert(pane) {
            break;
        }
        chain.push(pane);
        pane = next;
    }
    chain
}

/// Agents and their `children`, depth first.
pub fn flatten(agents: &[Value]) -> Vec<&Value> {
    let mut out = Vec::new();
    for agent in agents {
        out.push(agent);
        out.extend(flatten(items(get(agent, "children"))));
    }
    out
}

pub fn mission_needs(m: &Value, project: &Value) -> bool {
    let crew: Vec<&Value> = match get(m, "crew") {
        Some(Value::Array(crew)) => crew.iter().collect(),
        _ => flatten(items(get(project, "agents")))
            .into_iter()
            .filter(|a| get(a, "board_mission") == get(m, "id"))
            .collect(),
    };
    get(m, "needs_you") == Some(&Value::Bool(true))
        || text(get(m, "status")) == "needs-decision"
        || crew.iter().any(|a| text(get(a, "status")) == "needs you")
}

pub fn attention_count(project: &Value) -> usize {
    let missions: Vec<&Value> = items(get(project, "missions"))
        .iter()
        .filter(|m| mission_needs(m, project))
        .collect();
    // Pinned agents can appear in crew through log authorship alone.
    let covered: Vec<&Value> = missions
        .iter()
        .flat_map(|m| items(get(m, "crew")))
        .filter(|a| !text(get(a, "name")).is_empty() && text(get(a, "status")) == "needs you")
        .filter_map(|a| get(a, "name"))
        .collect();
    missions.len()
        + flatten(items(get(project, "agents")))
            .into_iter()
            .filter(|a| {
                matches!(text(get(a, "status")), "needs you" | "permission")
                    && text(get(a, "board_mission")).is_empty()
                    && get(a, "name").is_none_or(|n| !covered.contains(&n))
            })
            .count()
}
