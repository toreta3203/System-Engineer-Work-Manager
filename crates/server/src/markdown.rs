//! Markdown → HTML. 원본에 섞인 HTML은 그대로 실행하지 않고 글자로 보여준다.

use pulldown_cmark::{html, CowStr, Event, Options, Parser, Tag};

pub fn render(md: &str) -> String {
    let md = wikilinks_to_links(md);
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    let parser = Parser::new_ext(&md, opts).map(|ev| match ev {
        Event::Html(s) | Event::InlineHtml(s) => Event::Text(s),
        Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
            Event::Start(Tag::Link { link_type, dest_url: safe_url(dest_url), title, id })
        }
        Event::Start(Tag::Image { link_type, dest_url, title, id }) => {
            Event::Start(Tag::Image { link_type, dest_url: safe_url(dest_url), title, id })
        }
        other => other,
    });
    let mut out = String::new();
    html::push_html(&mut out, parser);
    out
}

/// `javascript:` 같은 위험한 주소를 막는다.
fn safe_url(u: CowStr<'_>) -> CowStr<'_> {
    let lower = u.trim().to_ascii_lowercase();
    let ok = lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("obsidian://")
        || lower.starts_with("mailto:")
        || lower.starts_with('/')
        || lower.starts_with('#')
        || !lower.contains(':');
    if ok {
        u
    } else {
        CowStr::Borrowed("#")
    }
}

/// `[[대상|별칭]]` → 통합 검색으로 가는 링크. (코드 블록 안은 건드리지 않는다.)
fn wikilinks_to_links(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    let mut fence: Option<String> = None;
    for line in md.split_inclusive('\n') {
        let t = line.trim_start();
        let tick = t.chars().take_while(|&c| c == '`' || c == '~').collect::<String>();
        if let Some(f) = &fence {
            if tick.len() >= f.len() && tick.starts_with(&f[..1]) {
                fence = None;
            }
            out.push_str(line);
            continue;
        }
        if tick.len() >= 3 {
            fence = Some(tick);
            out.push_str(line);
            continue;
        }
        let mut rest = line;
        while let Some(s) = rest.find("[[") {
            let Some(e) = rest[s + 2..].find("]]") else { break };
            let inner = &rest[s + 2..s + 2 + e];
            let target = inner.split(['|', '#']).next().unwrap_or("").trim();
            let label = inner.split_once('|').map(|(_, a)| a.trim()).unwrap_or(target);
            out.push_str(&rest[..s]);
            if target.is_empty() {
                out.push_str(&rest[s..s + 4 + e]);
            } else {
                let q = ewm_core_api::url_encode(&format!("\"{target}\""));
                out.push_str(&format!("[{}](/search?kind=doc&q={q})", label.replace(['[', ']'], "")));
            }
            rest = &rest[s + 4 + e..];
        }
        out.push_str(rest);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_html_is_escaped() {
        let h = render("hello <script>alert(1)</script>\n\n<div>x</div>");
        assert!(!h.contains("<script>"));
        assert!(h.contains("&lt;script&gt;"));
        assert!(!h.contains("<div>"));
    }

    #[test]
    fn javascript_links_blocked() {
        let h = render("[x](javascript:alert(1)) [y](https://a.b) [z](obsidian://open?vault=a)");
        assert!(!h.contains("javascript:"));
        assert!(h.contains("https://a.b"));
        assert!(h.contains("obsidian://open"));
    }

    #[test]
    fn wikilinks_become_search_links_outside_code() {
        let h = render("see [[NIC 조치|NIC]]\n\n```\n[[keep]]\n```\n");
        assert!(h.contains("href=\"/search?kind=doc&amp;q=%22NIC%20%EC%A1%B0%EC%B9%98%22\""));
        assert!(h.contains(">NIC</a>"));
        assert!(h.contains("[[keep]]"));
    }
}
