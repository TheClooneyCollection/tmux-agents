mod documents;
mod inline;
mod markdown;
use crate::units::Outcome;
use std::ffi::OsString;
use ta_core::{board::model::get, json::Value};

const PAGE: &str = include_str!("../../../assets/board.html");
const UNAVAILABLE: &str = "This document is unavailable";

pub fn run(args: &[OsString]) -> Outcome {
    super::http::serve(args, PAGE, document)
}

fn field<'a>(v: &'a Value, key: &str) -> &'a str {
    match get(v, key) {
        Some(Value::String(s) | Value::Number(s)) => s,
        _ => "",
    }
}

fn rows<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    match get(v, key) {
        Some(Value::Array(a)) => a,
        _ => &[],
    }
}

fn root(v: &Value) -> &str {
    get(v, "root").map_or("repo", |_| field(v, "root"))
}

fn unique<T>(mut items: impl Iterator<Item = T>) -> Option<T> {
    let first = items.next()?;
    items.next().is_none().then_some(first)
}

fn decode(s: &str) -> String {
    let mut bytes = s.as_bytes();
    let mut out = Vec::new();
    while let Some((&c, rest)) = bytes.split_first() {
        bytes = rest;
        if let (b'%', [a, b, tail @ ..]) = (c, rest) {
            if a.is_ascii_hexdigit() && b.is_ascii_hexdigit() {
                out.push(u8::from_str_radix(std::str::from_utf8(&rest[..2]).unwrap(), 16).unwrap());
                bytes = tail;
                continue;
            }
        }
        out.push(c);
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn encode(s: &str) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b' ' => out.push('+'),
            b'-' | b'_' | b'.' | b'~' | b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' => {
                out.push(b as char)
            }
            _ => write!(out, "%{b:02X}").unwrap(),
        }
    }
    out
}

fn document(q: &str, data: Option<&Value>) -> (u16, String) {
    let parse = |s: &str| decode(&s.replace('+', " "));
    let params: Vec<_> = q
        .split('&')
        .filter_map(|s| s.split_once('='))
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| (parse(k), parse(v)))
        .collect();
    let param = |key: &str| {
        params
            .iter()
            .find(|(k, _)| k == key)
            .map_or("", |(_, v)| v.as_str())
    };
    let view = match param("view") {
        v @ ("lanes" | "timeline") => v,
        _ => "list",
    };
    let mut project = param("project");
    let id = param("mission");
    let matches = data
        .into_iter()
        .flat_map(|v| rows(v, "projects"))
        .filter(|p| project.is_empty() || field(p, "project") == project)
        .flat_map(|p| rows(p, "missions").iter().map(move |m| (p, m)))
        .filter(|(_, m)| field(m, "id") == id);
    let result = if let Some((p, m)) = unique(matches) {
        project = field(p, "project");
        documents::read(p, m, param("report"), param("path"), param("root")).map(
            |(doc, title, text)| {
                let link = |target: &str| link(target, doc, m, project, view);
                (title, markdown::render(&text, &link))
            },
        )
    } else if data.is_none_or(|d| get(d, "projects").is_none()) {
        Err(UNAVAILABLE.into())
    } else {
        Err("This mission is missing or ambiguous".into())
    };
    response(result, project, id, view)
}

fn response(
    result: Result<(String, String), String>,
    project: &str,
    id: &str,
    view: &str,
) -> (u16, String) {
    match result {
        Ok((title, body)) => (200, page(project, id, view, &title, &body)),
        Err(reason) => (
            404,
            page(
                project,
                id,
                view,
                "Document unavailable",
                &format!(
                    "<h1>Document unavailable</h1><p>{}</p>",
                    inline::escape(&reason)
                ),
            ),
        ),
    }
}

fn normalize(path: &str) -> String {
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => (),
            ".." if parts.last().is_some_and(|s| *s != "..") => {
                parts.pop();
            }
            ".." if path.starts_with('/') => (),
            _ => parts.push(part),
        }
    }
    let prefix = if path.starts_with("//") && !path.starts_with("///") {
        "//"
    } else if path.starts_with('/') {
        "/"
    } else {
        ""
    };
    format!("{prefix}{}", parts.join("/"))
}

fn link(target: &str, doc: &Value, m: &Value, project: &str, view: &str) -> Option<String> {
    if target.starts_with('#') {
        return Some(target.into());
    }
    if let Some((scheme, rest)) = target.split_once("://") {
        if matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https")
            && !rest.split(['/', '?', '#']).next()?.is_empty()
        {
            return Some(target.into());
        }
    }
    let (path, anchor) = target.split_once('#').unwrap_or((target, ""));
    let path = path.strip_suffix('?').unwrap_or(path);
    if path.starts_with("//")
        || path.contains('?')
        || path.split('/').next()?.contains(':')
        || !path.to_ascii_lowercase().ends_with(".md")
    {
        return None;
    }
    let dir = field(doc, "path").rsplit_once('/').map_or("", |(d, _)| d);
    let path = normalize(
        &std::path::Path::new(dir)
            .join(decode(path))
            .to_string_lossy(),
    );
    let next = unique(
        rows(m, "docs")
            .iter()
            .filter(|d| field(d, "path") == path && root(d) == root(doc)),
    )?;
    let mut url = format!(
        "/doc?project={}&mission={}&view={view}&path={}&root={}",
        encode(project),
        encode(field(m, "id")),
        encode(&path),
        encode(root(next))
    );
    if !anchor.is_empty() {
        url.push('#');
        url.push_str(anchor)
    }
    Some(url)
}

fn page(project: &str, id: &str, view: &str, title: &str, body: &str) -> String {
    let style = PAGE
        .split_once("<style>")
        .unwrap()
        .1
        .split_once("</style>")
        .unwrap()
        .0;
    let back = inline::escape(&format!(
        "/?scope=project&project={}&mode={view}&mission={}",
        encode(project),
        encode(&format!("{project}/{id}"))
    ));
    let meta = inline::escape(&format!("{project} / {id} / {title}"));
    let title = inline::escape(title);
    format!(
        r##"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{title}</title><style>{style}
.doc{{max-width:820px;margin:auto;padding:24px 20px 60px;overflow-wrap:anywhere}}.doc h1,.doc h2,.doc h3,.doc h4{{margin:24px 0 12px}}.doc p,.doc ul,.doc ol,.doc pre,.doc blockquote{{margin:12px 0}}.doc li p{{margin:4px 0}}.doc a{{color:var(--accent)}}.doc pre{{padding:14px;background:var(--track);white-space:pre-wrap;overflow-wrap:anywhere}}.doc code{{font-size:.9em}}.doc blockquote{{border-left:3px solid var(--line);padding-left:16px}}.table-scroll{{overflow-x:auto}}table{{border-collapse:collapse;width:100%}}th,td{{border:1px solid var(--line);padding:8px;text-align:left}}
</style><header><div class="top"><a href="{back}">Back to mission dossier</a><label>Theme <select id="theme"><option value="auto">Auto</option><option value="light">Light</option><option value="dark">Dark</option></select></label></div></header><main class="doc"><p class="meta">{meta}</p>{body}</main><script>
const theme=document.querySelector('#theme'),scheme=matchMedia('(prefers-color-scheme: dark)');
try{{theme.value=localStorage.getItem('board-theme')||'auto';}}catch(_){{}}
function apply(){{document.documentElement.dataset.theme=theme.value==='auto'?(scheme.matches?'dark':'light'):theme.value;}}
theme.addEventListener('change',()=>{{try{{localStorage.setItem('board-theme',theme.value);}}catch(_){{}}apply();}});scheme.addEventListener('change',apply);apply();
</script></html>"##
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};
    use ta_core::json::parse;

    #[test]
    fn registered_pages() {
        let dir = std::env::temp_dir().join(format!("ta-doc-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(
            dir.join("a.md"),
            "# Plan\n[go](./b.md#x) [private](c.md) [bad](javascript:abc)",
        )
        .unwrap();
        symlink("../outside.md", dir.join("link.md")).unwrap();
        let data=parse(&format!(r#"{{"projects":[{{"project":"P Q","repo":"{}","missions":[{{"id":"M1","docs":[{{"path":"a.md"}},{{"path":"b.md"}},{{"path":"link.md"}},{{"report":"r000000000000","expires":1}}]}}]}}]}}"#,dir.display())).unwrap();
        let request = |q: &str| document(&format!("mission=M1&view=timeline&{q}"), Some(&data));
        let (status, body) = request("path=a.md");
        assert_eq!(status, 200);
        assert!(body.contains(r#"<h1 id="plan">Plan</h1><p><a href="/doc?project=P+Q&amp;mission=M1&amp;view=timeline&amp;path=b.md&amp;root=repo#x">go</a> private bad</p>"#));
        for (query, reason) in [
            ("path=b.md", "File not found at b.md"),
            ("path=c.md", "not registered for M1"),
            ("path=link.md", "outside its registered root"),
            ("report=r000000000000", "has expired"),
        ] {
            let (status, body) = request(query);
            assert_eq!(status, 404);
            assert!(body.contains(reason));
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn page_matches_python() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../bin/tmux-agents-board-serve.py"
        );
        let python = fs::read_to_string(path).unwrap();
        let start = python.find("PAGE = r'''").unwrap() + 11;
        let end = start + python[start..].find("'''").unwrap();
        assert!(
            PAGE == &python[start..end],
            "board.html differs from the Python PAGE"
        );
    }

    #[test]
    fn escaped_blocks() {
        let text = "> **bold** and _em_\n\n- a\n  1. b\n\n~~~\n<x>\n~~~\n\nx|y\n--|--\n`a`|&";
        assert_eq!(
            markdown::render(text, &|_| None),
            concat!(
                "<blockquote><p><strong>bold</strong> and <em>em</em></p></blockquote>",
                "<ul><li><p>a</p><ol><li><p>b</p></li></ol></li></ul>",
                "<pre><code>&lt;x&gt;</code></pre>",
                r#"<div class="table-scroll"><table><thead><tr><th>x</th><th>y</th></tr></thead><tbody><tr><td><code>a</code></td><td>&amp;</td></tr></tbody></table></div>"#
            )
        );
    }
}
