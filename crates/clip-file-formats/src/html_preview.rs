//! Inert, bounded HTML blocks shared by document readers. No scripts or resource fetching.
/// Inert document elements. Scripts, styles and embedded objects are omitted.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// A heading and its level.
    Heading(u8, String),
    /// A paragraph of readable text.
    Text(String),
    /// A local image and its alternative text.
    Image(String, String),
}

/// Page columns available without fetching links or decoding linked assets.
#[derive(Default)]
pub struct PageInfo {
    pub title: String,
    pub language: String,
    pub host: String,
    pub scheme: String,
    pub links: Option<usize>,
}

impl PageInfo {
    /// Only retain the destination's host and scheme. Never store credentials,
    /// query parameters, fragments or paths in sort keys.
    pub fn set_location(&mut self, raw: &str) {
        if raw.len() <= 4096
            && let Ok(url) = url::Url::parse(raw)
            && matches!(url.scheme(), "http" | "https")
            && url.username().is_empty()
            && url.password().is_none()
            && let Some(host) = url.host_str()
        {
            self.host = host.into();
            self.scheme = url.scheme().into();
        }
    }
}

/// Inspect the first declared title and canonical URL, with the first heading
/// as a fallback for small saved snippets.
pub fn properties(html: &str) -> Result<PageInfo, String> {
    let doc = document(html)?;
    let root = doc.root_element();
    let mut info = PageInfo {
        language: root.attr("lang").unwrap_or_default().into(),
        ..Default::default()
    };
    let mut heading = None;
    let mut links = 0;
    for el in root.descendent_elements() {
        match el.value().name() {
            "title"
                if info.title.is_empty()
                    && el
                        .parent()
                        .and_then(scraper::ElementRef::wrap)
                        .is_some_and(|p| p.value().name() == "head") =>
            {
                info.title = el.text().collect::<String>().trim().into()
            }
            "h1" if heading.is_none() => heading = Some(el),
            "a" if el.attr("href").is_some() => links += 1,
            "link"
                if el
                    .attr("rel")
                    .is_some_and(|s| s.eq_ignore_ascii_case("canonical")) =>
            {
                info.set_location(el.attr("href").unwrap_or_default())
            }
            _ => {}
        }
    }
    if info.title.is_empty()
        && let Some(h1) = heading
    {
        info.title = html_text(h1)
    }
    info.links = Some(links);
    Ok(info)
}

/// Read the saved page's MIME headers and, for small complete archives, the
/// HTML part. Attached media and styles are never resolved.
pub fn archived_properties(input: &[u8], complete: bool) -> Result<PageInfo, String> {
    let parser = mail_parser::MessageParser::new()
        .max_depth(16)
        .max_parts(256)
        .max_encoded_nesting(1);
    let message = if complete && input.len() <= 1 << 20 {
        parser.parse(input)
    } else {
        parser.parse_headers(input)
    }
    .ok_or("Missing saved page headers")?;
    let part = message.parts().find(|p| p.is_content_type("text", "html"));
    let mut info = part
        .as_ref()
        .and_then(|p| p.text())
        .and_then(|text| properties(&text).ok())
        .unwrap_or_default();
    if let Some(title) = message.subject().filter(|t| !t.trim().is_empty()) {
        info.title = title.into()
    }
    let snapshot = message.headers().value("Snapshot-Content-Location");
    if let Some(address) = snapshot
        .and_then(|v| v.as_text())
        .or_else(|| part.and_then(|p| p.content_location()))
    {
        info.set_location(address)
    }
    Ok(info)
}

/// Reads headings, paragraphs and caller-approved image references from HTML.
///
/// The resolver identifies local resources; this function never opens them.
///
/// # Errors
/// Rejects bodies exceeding byte, markup, node, nesting or display-block budgets.
pub fn parse(html: &str, resolve: impl Fn(&str) -> Option<String>) -> Result<Vec<Block>, String> {
    let doc = document(html)?;
    let root = doc.root_element();
    let body = root
        .descendent_elements()
        .find(|n| n.value().name() == "body")
        .ok_or("Missing HTML body")?;
    let mut blocks = Vec::new();
    content(body, &resolve, &mut blocks);
    if blocks.len() > 4096 {
        return Err("HTML has too many display blocks".into());
    }
    Ok(blocks)
}
fn document(html: &str) -> Result<scraper::Html, String> {
    if html.len() > 2 * 1024 * 1024 || html.bytes().filter(|b| *b == b'<').count() > 16_384 {
        return Err("HTML exceeds the reader budget".into());
    }
    let doc = scraper::Html::parse_document(html);
    let root = doc.root_element();
    if root.descendants().take(100_001).count() > 100_000
        || root
            .descendants()
            .any(|node| node.ancestors().take(130).count() >= 130)
    {
        return Err("HTML is too large or deeply nested".into());
    }
    Ok(doc)
}
fn html_text(node: scraper::ElementRef<'_>) -> String {
    node.descendants()
        .filter(|node| {
            !node
                .ancestors()
                .filter_map(scraper::ElementRef::wrap)
                .any(|parent| matches!(parent.value().name(), "script" | "style" | "head"))
        })
        .filter_map(|node| node.value().as_text())
        .map(|text| &**text)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn content(
    node: scraper::ElementRef<'_>,
    resolve: &impl Fn(&str) -> Option<String>,
    blocks: &mut Vec<Block>,
) {
    let name = node.value().name();
    match name {
        "script" | "style" | "iframe" | "object" | "audio" | "video" => (),
        "img" => {
            if let Some(src) = node.attr("src").and_then(resolve) {
                blocks.push(Block::Image(src, node.attr("alt").unwrap_or("").into()));
            }
        }
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            blocks.push(Block::Heading(name.as_bytes()[1] - b'0', html_text(node)))
        }
        "p" | "li" | "pre" | "blockquote" | "dt" | "dd" | "figcaption" => {
            let value = html_text(node);
            if !value.is_empty() {
                blocks.push(Block::Text(value));
            }
            for image in node
                .descendent_elements()
                .filter(|n| n.value().name() == "img")
            {
                content(image, resolve, blocks);
            }
        }
        _ => {
            for child in node.children() {
                if let Some(element) = scraper::ElementRef::wrap(child) {
                    content(element, resolve, blocks);
                } else if let Some(text) = child.value().as_text()
                    && !text.trim().is_empty()
                {
                    blocks.push(Block::Text(text.trim().into()));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_html_is_inert_and_resources_need_explicit_resolution() {
        let html = "<h1>Heading</h1><p>sun<strong>lit</strong> &amp; sea<style>hidden</style><script>hidden</script><img src='file:///etc/passwd'>";
        let blocks = parse(html, |_| None).unwrap();
        assert!(blocks.contains(&Block::Heading(1, "Heading".into())));
        assert!(blocks.contains(&Block::Text("sunlit & sea".into())));
        assert!(!format!("{blocks:?}").contains("passwd"));
    }
    #[test]
    fn display_limits_reject_excessive_depth_and_markup() {
        let deep = format!("{}x{}", "<div>".repeat(140), "</div>".repeat(140));
        assert!(parse(&deep, |_| None).is_err());
        assert!(parse(&"<p>x</p>".repeat(9000), |_| None).is_err());
    }
}
