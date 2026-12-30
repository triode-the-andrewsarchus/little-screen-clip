//! Reassemble only saved resources. The receiver additionally enforces an
//! opaque sandbox, script disabling, blocked network and a restrictive CSP.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use mail_parser::MessageParser;
use regex::Regex;
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};
use url::Url;

const LIMIT: usize = 1 << 20;
type Parts = HashMap<String, Arc<str>>;

fn address(base: &Url, reference: &str) -> Option<String> {
    if reference.len() > 4096 {
        return None;
    }
    let mut url = base.join(&reference.replace("&amp;", "&")).ok()?;
    url.set_fragment(None);
    Some(url.into())
}

static IMAGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:\b(?:src|poster)\s*=\s*|url\(\s*)["']?([^"'\s<>)]+)"#).unwrap()
});
static LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<link\s[^<>]*?\bhref\s*=\s*["']?([^"'\s<>]+)[^<>]*>"#).unwrap()
});

fn replace(text: &str, base: &Url, parts: &Parts, pattern: &Regex, group: usize) -> Option<String> {
    if text.len() > LIMIT {
        return None;
    }
    let mut out = String::new();
    let mut last = 0;
    for (i, capture) in pattern.captures_iter(text).enumerate() {
        if i >= 4096 {
            return None;
        }
        let Some(key) = address(base, &capture[1]) else {
            continue;
        };
        let Some(payload) = parts.get(&key) else {
            continue;
        };
        let hit = capture.get(group)?;
        out.push_str(&text[last..hit.start()]);
        if out.len() + payload.len() > LIMIT {
            return None;
        }
        out.push_str(payload);
        last = hit.end();
    }
    out.push_str(&text[last..]);
    (out.len() <= LIMIT).then_some(out)
}

pub(super) fn reconstruct(input: &[u8]) -> Option<Arc<str>> {
    let message = MessageParser::new()
        .max_depth(32)
        .max_parts(1024)
        .max_encoded_nesting(2)
        .parse(input)?;
    let html = message
        .parts()
        .find(|part| part.is_content_type("text", "html"))?;
    let base = Url::parse("https://offline.invalid/")
        .ok()?
        .join(html.content_location().unwrap_or(""))
        .ok()?;
    let mut images = Parts::new();
    let mut styles = Parts::new();
    let mut total = 0;
    for part in message.parts() {
        let Some(kind) = ["png", "jpeg", "gif", "webp", "avif", "bmp"]
            .iter()
            .find(|k| part.is_content_type("image", k))
        else {
            continue;
        };
        let bytes = part.decoded();
        if bytes.len() > LIMIT || total + bytes.len() > LIMIT {
            continue;
        }
        let value: Arc<str> = format!("data:image/{kind};base64,{}", STANDARD.encode(bytes)).into();
        total += value.len();
        if let Some(key) = part.content_location().and_then(|p| address(&base, p)) {
            images.insert(key, value.clone());
        }
        if let Some(id) = part.content_id() {
            images.insert(format!("cid:{}", id.trim_matches(['<', '>'])), value);
        }
    }
    for part in message.parts().filter(|p| p.is_content_type("text", "css")) {
        let Some(path) = part.content_location().and_then(|p| address(&base, p)) else {
            continue;
        };
        let source = part.text()?;
        if source.to_ascii_lowercase().contains("</style") {
            continue;
        }
        let body = replace(&source, &Url::parse(&path).ok()?, &images, &IMAGE, 1)?;
        total += body.len();
        if total > LIMIT {
            return None;
        }
        styles.insert(path, format!("<style>{body}</style>").into());
    }
    let body = replace(&html.text()?, &base, &images, &IMAGE, 1)?;
    replace(&body, &base, &styles, &LINK, 0).map(Arc::from)
}

#[test]
fn relative_css_and_content_ids_resolve_inside_saved_message() {
    let archive=b"MIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=test\r\n\r\n--test\r\nContent-Type: text/html\r\nContent-Location: https://example.org/site/index.html\r\n\r\n<link href=\"css/main.css\"><img src=\"cid:photo\">\r\n--test\r\nContent-Type: text/css\r\nContent-Location: css/main.css\r\n\r\nbody{background:url(../media.png)}\r\n--test\r\nContent-Type: image/png\r\nContent-Location: media.png\r\nContent-ID: <photo>\r\nContent-Transfer-Encoding: base64\r\n\r\nYWJj\r\n--test--\r\n";
    let doc = reconstruct(archive).unwrap();
    assert!(doc.contains("<style>body"), "{doc}");
    assert_eq!(doc.matches("data:image/png;base64,YWJj").count(), 2);
}
#[test]
fn repeated_resource_expansion_stops_at_layout_limit() {
    let base = Url::parse("https://example.org").unwrap();
    let data = Parts::from([("cid:x".into(), Arc::from("a".repeat(LIMIT / 2)))]);
    assert!(replace(&"<img src=cid:x>".repeat(4), &base, &data, &IMAGE, 1).is_none());
}
