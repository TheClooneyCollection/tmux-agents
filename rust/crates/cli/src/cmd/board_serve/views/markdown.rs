use pulldown_cmark::{html, Event, Options, Parser, Tag, TagEnd};

fn slug(source: &str) -> String {
    source
        .lines()
        .next()
        .unwrap_or_default()
        .trim_start()
        .trim_start_matches('#')
        .trim_start()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || " _-".contains(*c))
        .collect::<String>()
        .replace(' ', "-")
}

pub(super) fn render(source: &str, link: &dyn Fn(&str) -> Option<String>) -> String {
    let parser = Parser::new_ext(source, Options::ENABLE_TABLES);
    let mut links = Vec::new();
    let events = parser.into_offset_iter().filter_map(|(mut event, range)| {
        match &mut event {
            // The board serves untrusted documents. Never emit their raw HTML or
            // fetch image URLs. Keep image descriptions and rejected link labels.
            Event::Html(text) | Event::InlineHtml(text) => return Some(Event::Text(text.clone())),
            Event::Start(Tag::Image { .. }) | Event::End(TagEnd::Image) => return None,
            Event::Start(Tag::Link { dest_url, .. }) => {
                let url = link(dest_url);
                links.push(url.is_some());
                *dest_url = url?.into();
            }
            Event::End(TagEnd::Link) if !links.pop().unwrap_or(false) => return None,
            Event::Start(Tag::Heading { id, .. }) => *id = Some(slug(&source[range]).into()),
            _ => {}
        }
        Some(event)
    });
    // Only these constant wrappers are trusted HTML.
    let events = events
        .flat_map(|event| match event {
            Event::Start(Tag::Table(_)) => [
                Some(Event::Html(r#"<div class="table-scroll">"#.into())),
                Some(event),
            ],
            Event::End(TagEnd::Table) => [Some(event), Some(Event::Html("</div>\n".into()))],
            _ => [Some(event), None],
        })
        .flatten();
    let mut out = String::new();
    html::push_html(&mut out, events);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn html_and_images_are_inert_and_link_labels_survive() {
        let source = "<script>bad()</script>\n\ninline <b>text</b> ![alt](https://example.org/private) [**blocked**](javascript:bad)";
        let out = render(source, &|_| None);
        assert!(out.contains("&lt;script&gt;bad()&lt;/script&gt;"));
        assert!(out.contains("&lt;b&gt;text&lt;/b&gt; alt <strong>blocked</strong>"));
        assert!(!out.contains("<img") && !out.contains("<a ") && !out.contains("</a>"));
    }
    #[test]
    fn references_go_through_the_same_filter_as_inline_links() {
        let out = render(
            "# **Plan** 中文\n\n[ok][a] [no][b] [end](#plan)\n\n[a]: next.md\n[b]: hidden.md",
            &|s| match s {
                "next.md" => Some("/doc?x=1&y=2".into()),
                "#plan" => Some(s.into()),
                _ => None,
            },
        );
        assert!(out.contains(r#"<h1 id="plan-中文"><strong>Plan</strong> 中文</h1>"#));
        assert!(out.contains(r##"<a href="/doc?x=1&amp;y=2">ok</a> no <a href="#plan">end</a>"##));
    }
}
