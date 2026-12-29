pub(super) type Link<'a> = dyn Fn(&str) -> Option<String> + 'a;
pub(super) fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn hyperlink(s: &str, link: &Link, depth: u8) -> Option<(String, usize)> {
    let (label, tail) = s[1..].split_once("](")?;
    if label.is_empty() || label.contains(']') {
        return None;
    }
    let (target, rest) = tail.split_once(')')?;
    if target.is_empty() || target.contains(char::is_whitespace) {
        return None;
    }
    let label = render(label, link, depth + 1);
    let text = if let Some(url) = link(target) {
        format!(r#"<a href="{}">{label}</a>"#, escape(&url))
    } else {
        label
    };
    Some((text, s.len() - rest.len()))
}

fn token(line: &str, i: usize, link: &Link, depth: u8) -> Option<(String, usize)> {
    let s = &line[i..];
    let marker = s.as_bytes()[0];
    if marker == b'[' {
        return hyperlink(s, link, depth);
    }
    if marker == b'`' {
        let count = s.bytes().take_while(|b| *b == marker).count();
        for n in (1..=count.min(s.len().saturating_sub(1) / 2)).rev() {
            let start = n + s[n..].chars().next()?.len_utf8();
            if let Some(pos) = s[start..].find(&s[..n]) {
                let end = start + pos;
                return Some((format!("<code>{}</code>", escape(&s[n..end])), end + n));
            }
        }
        return None;
    }
    for n in [2, 1] {
        if n == 2 && s.as_bytes().get(1) != Some(&marker) {
            continue;
        }
        if n == 1 && line[..i].ends_with(word) {
            continue;
        }
        let start = n + s[n..].chars().next()?.len_utf8();
        let tag = if n == 2 { "strong" } else { "em" };
        for (pos, _) in s[start..].match_indices(&s[..n]) {
            let end = start + pos;
            if n == 1 && s[end + 1..].starts_with(word) {
                continue;
            }
            let body = render(&s[n..end], link, depth + 1);
            return Some((format!("<{tag}>{body}</{tag}>"), end + n));
        }
    }
    None
}

pub(super) fn render(s: &str, link: &Link, depth: u8) -> String {
    if depth > 8 {
        return escape(s);
    }
    let mut out = String::new();
    for line in s.split_inclusive('\n') {
        let mut start = 0;
        let mut cursor = 0;
        let text = line.trim_end_matches('\n');
        while let Some(at) = text[cursor..].find(['`', '[', '*', '_']) {
            let i = cursor + at;
            if let Some((html, len)) = token(text, i, link, depth) {
                out.push_str(&escape(&line[start..i]));
                out.push_str(&html);
                start = i + len;
                cursor = start;
            } else {
                cursor = i + 1
            }
        }
        out.push_str(&escape(&line[start..]));
    }
    out
}
