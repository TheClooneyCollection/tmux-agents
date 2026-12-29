use super::inline::{self, escape, Link};

pub(super) fn render(s: &str, link: &Link) -> String {
    let mut expanded = String::new();
    let mut column = 0;
    for c in s.chars() {
        if c == '\t' {
            let spaces = 4 - column % 4;
            expanded.push_str(&" ".repeat(spaces));
            column += spaces
        } else {
            expanded.push(c);
            column = if matches!(c, '\r' | '\n') {
                0
            } else {
                column + 1
            }
        }
    }
    let text = expanded.replace("\r\n", "\n");
    let lines: Vec<_> = text
        .split_terminator([
            '\n', '\r', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
        ])
        .collect();
    blocks(&lines, link, 0)
}

fn fence(line: &str) -> Option<&str> {
    let s = line.trim_start();
    let c = s.chars().next()?;
    if !matches!(c, '`' | '~') {
        return None;
    }
    let n = s.len() - s.trim_start_matches(c).len();
    (n >= 3).then_some(&s[..n])
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let body = line.trim_start_matches('#');
    let n = line.len() - body.len();
    ((1..=6).contains(&n) && body.starts_with(char::is_whitespace))
        .then_some((n, body.trim_start()))
}

fn indent(s: &str) -> usize {
    s.chars().take_while(|c| c.is_whitespace()).count()
}

fn item(line: &str) -> Option<(usize, bool, &str)> {
    let s = line.trim_start();
    let digits = s.trim_start_matches(|c: char| c.is_ascii_digit());
    let ordered = digits.len() != s.len();
    let tail = if ordered {
        digits.strip_prefix(['.', ')'])?
    } else {
        s.strip_prefix(['-', '+', '*'])?
    };
    tail.starts_with(char::is_whitespace)
        .then_some((indent(line), ordered, tail.trim_start()))
}

fn list(
    lines: &[&str],
    i: &mut usize,
    link: &Link,
    depth: u8,
    indent: usize,
    ordered: bool,
) -> String {
    let tag = if ordered { "ol" } else { "ul" };
    let mut out = format!("<{tag}>");
    while let Some(line) = lines.get(*i) {
        let Some((n, order, first)) = item(line) else {
            break;
        };
        if order != ordered || n != indent || first.is_empty() {
            break;
        }
        let width = line[..line.len() - first.len()].chars().count();
        let mut body = vec![first];
        *i += 1;
        while let Some(next) = lines.get(*i) {
            let trimmed = next.trim_start();
            let spaces = self::indent(next);
            if !trimmed.is_empty() && spaces <= indent {
                break;
            }
            body.push(if spaces <= width || trimmed.is_empty() {
                trimmed
            } else {
                next.char_indices()
                    .nth(width)
                    .map_or("", |(offset, _)| &next[offset..])
            });
            *i += 1;
        }
        out.push_str(&format!("<li>{}</li>", blocks(&body, link, depth + 1)));
    }
    format!("{out}</{tag}>")
}

fn separator(line: &str) -> bool {
    let s = line.trim();
    let s = s.strip_prefix('|').unwrap_or(s);
    let s = s.strip_suffix('|').unwrap_or(s);
    s.contains('|')
        && s.split('|').all(|cell| {
            let t = cell.trim();
            let t = t.strip_prefix(':').unwrap_or(t);
            let t = t.strip_suffix(':').unwrap_or(t);
            !t.is_empty() && t.trim_matches('-').is_empty()
        })
}

fn table(lines: &[&str], i: &mut usize, link: &Link) -> String {
    let row = |line: &str, tag: &str| {
        let cells: String = line
            .trim()
            .trim_matches('|')
            .split('|')
            .map(|s| format!("<{tag}>{}</{tag}>", inline::render(s.trim(), link, 0)))
            .collect();
        format!("<tr>{cells}</tr>")
    };
    let head = row(lines[*i], "th");
    *i += 2;
    let mut body = String::new();
    while let Some(line) = lines.get(*i).filter(|s| s.contains('|')) {
        body.push_str(&row(line, "td"));
        *i += 1;
    }
    format!(
        r#"<div class="table-scroll"><table><thead>{head}</thead><tbody>{body}</tbody></table></div>"#
    )
}

fn paragraph(lines: &[&str], i: &mut usize, link: &Link) -> String {
    let start = *i;
    *i += 1;
    while let Some(line) = lines.get(*i) {
        let s = line.trim_start();
        if s.is_empty()
            || heading(s).is_some()
            || s.starts_with('>')
            || item(s).is_some()
            || fence(s).is_some()
        {
            break;
        }
        if s.contains('|')
            && lines.get(*i + 1).is_some_and(|next| {
                let t = next.trim_start();
                let t = t.strip_prefix('|').unwrap_or(t).trim_start();
                t.starts_with('-') || t.starts_with(":-")
            })
        {
            break;
        }
        *i += 1;
    }
    format!(
        "<p>{}</p>",
        inline::render(&lines[start..*i].join("\n"), link, 0)
    )
}

fn blocks(lines: &[&str], link: &Link, depth: u8) -> String {
    if depth > 32 {
        return format!("<p>{}</p>", escape(&lines.join("\n")));
    }
    let mut out = String::new();
    let mut i = 0;
    while let Some(&line) = lines.get(i) {
        if line.trim().is_empty() {
            i += 1;
            continue;
        }
        if let Some(mark) = fence(line) {
            out.push_str(&code(lines, &mut i, mark));
        } else if let Some((level, title)) = heading(line).filter(|(_, t)| !t.is_empty()) {
            let slug: String = title
                .to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric() || " _-".contains(*c))
                .collect();
            out.push_str(&format!(
                r#"<h{level} id="{}">{}</h{level}>"#,
                slug.replace(' ', "-"),
                inline::render(title, link, 0)
            ));
            i += 1;
        } else if line.trim_start().starts_with('>') {
            let mut quote = Vec::new();
            while let Some(t) = lines.get(i).and_then(|s| s.trim_start().strip_prefix('>')) {
                quote.push(t.strip_prefix(' ').unwrap_or(t));
                i += 1;
            }
            out.push_str(&format!(
                "<blockquote>{}</blockquote>",
                blocks(&quote, link, depth + 1)
            ));
        } else if let Some((indent, ordered, _)) = item(line).filter(|(_, _, t)| !t.is_empty()) {
            out.push_str(&list(lines, &mut i, link, depth, indent, ordered));
        } else if line.contains('|') && lines.get(i + 1).is_some_and(|s| separator(s)) {
            out.push_str(&table(lines, &mut i, link));
        } else {
            out.push_str(&paragraph(lines, &mut i, link))
        }
    }
    out
}

fn code(lines: &[&str], i: &mut usize, mark: &str) -> String {
    *i += 1;
    let start = *i;
    while *i < lines.len()
        && !lines[*i]
            .trim()
            .strip_prefix(mark)
            .is_some_and(|tail| tail.bytes().all(|b| b == mark.as_bytes()[0]))
    {
        *i += 1
    }
    let body = escape(&lines[start..*i].join("\n"));
    *i += 1;
    format!("<pre><code>{body}</code></pre>")
}
