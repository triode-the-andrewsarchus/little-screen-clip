//! Passive document previews. Parsing never follows URLs, opens playlist entries
//! or evaluates embedded scripts. Only a user-selected local track can play.
mod colors;
mod cue;
pub mod score;
pub mod sprite;
use base64::{Engine, engine::general_purpose::STANDARD};
pub use colors::{CubeHeader, PHOTO_FRACTION as LUT_PHOTO_FRACTION, Swatch, swatches};
use little_clip_core::ImageThumbnail;
use std::{io::Cursor, path::Path};

pub struct Preview {
    pub title: String,
    pub content: Content,
    pub image: Option<ImageThumbnail>,
}
pub struct Track {
    pub label: String,
    pub source: String,
    pub number: Option<u8>,
    pub span: Option<TrackSpan>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackSpan {
    pub start: std::time::Duration,
    pub end: Option<std::time::Duration>,
}
pub enum Content {
    Inspection(Box<crate::inspection::Report>),
    Lines(Vec<(String, String)>),
    Html(Vec<(String, String)>, Option<std::sync::Arc<str>>),
    Link(String),
    Swatches(Vec<Swatch>),
    /// Original and graded halves, each with a photo above the color ramps.
    Chart,
    Score(Vec<score::Mark>),
    Sprite(sprite::Animation),
    Playlist(Vec<Track>),
}
impl Preview {
    fn new(title: impl Into<String>, content: Content) -> Self {
        Self {
            title: title.into(),
            content,
            image: None,
        }
    }
}
impl Content {
    pub fn heap_bytes(&self) -> usize {
        match self {
            Self::Lines(rows) | Self::Html(rows, _) => {
                let html = match self {
                    Self::Html(_, Some(text)) => text.len(),
                    _ => 0,
                };
                html + rows.capacity() * size_of::<(String, String)>()
                    + rows
                        .iter()
                        .map(|(k, v)| k.capacity() + v.capacity())
                        .sum::<usize>()
            }
            Self::Swatches(colors) => {
                colors.capacity() * size_of::<Swatch>()
                    + colors.iter().map(|v| v.name.capacity()).sum::<usize>()
            }
            Self::Inspection(report) => report.heap_bytes(),
            Self::Chart => 0,
            Self::Score(notes) => notes.capacity() * size_of::<score::Mark>(),
            Self::Sprite(anim) => anim.heap_bytes(),
            Self::Link(s) => s.capacity(),
            Self::Playlist(t) => {
                t.capacity() * size_of::<Track>()
                    + t.iter()
                        .map(|r| r.label.capacity() + r.source.capacity())
                        .sum::<usize>()
            }
        }
    }
}
pub fn parse(path: &Path, bytes: &[u8]) -> Result<Preview, String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "cube" {
        return colors::cube(std::str::from_utf8(bytes).map_err(|_| "Invalid LUT")?);
    }
    if matches!(ext.as_str(), "gpl" | "act" | "ase" | "pal") {
        return colors::read(&ext, bytes);
    }
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("Document exceeds the preview limit".into());
    }
    if ext == "mxl" {
        return score::compressed(bytes);
    }
    if ext == "webloc" {
        let plist = plist::Value::from_reader(Cursor::new(bytes)).map_err(|e| e.to_string())?;
        return shortcut(
            plist
                .as_dictionary()
                .and_then(|d| d.get("URL"))
                .and_then(plist::Value::as_string),
        );
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "Expected UTF-8")?
        .trim_start_matches('\u{feff}');
    match ext.as_str() {
        "musicxml" | "abc" | "ly" | "ily" => score::read(&ext, text),
        "vcf" | "vcard" => contact(text, true),
        "gdoc" | "gsheet" | "gslides" | "gdraw" | "gform" => {
            #[derive(serde::Deserialize)]
            struct DriveShortcut {
                url: String,
            }
            let link: DriveShortcut = serde_json::from_str(text)
                .map_err(|_| "Expected a Drive shortcut with a document URL")?;
            shortcut(Some(&link.url))
        }
        "url" => shortcut(
            text.lines()
                .filter_map(|s| s.split_once('='))
                .find(|(k, _)| k.trim().eq_ignore_ascii_case("url"))
                .map(|(_, s)| s),
        ),
        "htm" | "html" | "xhtml" => html(text),
        "m3u" | "m3u8" | "pls" | "xspf" | "asx" => playlist(&ext, text),
        "cue" => cue::parse(text),
        _ => Err("Unknown preview format".into()),
    }
}
fn shortcut(address: Option<&str>) -> Result<Preview, String> {
    let raw = address.ok_or("Missing web address")?.trim();
    let url = url::Url::parse(raw).map_err(|_| "Invalid shortcut")?;
    if raw.len() > 2048
        || !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Only public HTTP or HTTPS addresses without credentials are supported".into());
    }
    Ok(Preview::new(
        url.host_str().ok_or("Missing web host")?,
        Content::Link(url.to_string()),
    ))
}
/// Count only complete records. An indented physical line continues a value.
pub fn contact_count(text: &str) -> Option<usize> {
    let (mut open, mut count) = (false, 0);
    for line in text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim_end)
    {
        if line.eq_ignore_ascii_case("BEGIN:VCARD") {
            if open {
                return None;
            }
            open = true;
        } else if line.eq_ignore_ascii_case("END:VCARD") {
            if !open {
                return None;
            }
            count += 1;
            open = false;
        }
    }
    (!open && count > 0).then_some(count)
}

/// Extract the first card's text fields without decoding embedded artwork.
pub fn contact_fields(text: &str) -> Result<Vec<(String, String)>, String> {
    if text.len() > 4 << 20 {
        return Err("Contact exceeds the preview limit".into());
    }
    match contact(text.trim_start_matches('\u{feff}'), false)?.content {
        Content::Lines(lines) => Ok(lines),
        _ => Err("No contact fields".into()),
    }
}
fn contact(text: &str, include_photo: bool) -> Result<Preview, String> {
    let unfolded = text
        .replace("\r\n", "\n")
        .replace("\n ", "")
        .replace("\n\t", "");
    let mut lines = unfolded
        .lines()
        .map(str::trim)
        .skip_while(|s| !s.eq_ignore_ascii_case("BEGIN:VCARD"));
    lines.next().ok_or("No vCard found")?;
    let mut name = "Contact".to_string();
    let mut fields = Vec::new();
    let mut image = None;
    for line in lines
        .take(512)
        .take_while(|s| !s.eq_ignore_ascii_case("END:VCARD"))
    {
        let Some((prop, value)) = line.split_once(':') else {
            continue;
        };
        let key = prop
            .split(';')
            .next()
            .unwrap_or("")
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_uppercase();
        let label = match key.as_str() {
            "FN" => {
                name = value.chars().take(192).collect();
                "Formatted name"
            }
            "PHOTO" => {
                if include_photo && image.is_none() {
                    image = photo(value)
                }
                continue;
            }
            "ORG" => "Company",
            "TITLE" => "Role",
            "EMAIL" => "Email",
            "TEL" => "Phone",
            "URL" => "Website",
            "ADR" => "Address",
            "N" => "Name",
            "NOTE" => "Note",
            _ => continue,
        };
        let field = value
            .trim_matches(';')
            .replace("\\,", ",")
            .replace("\\n", " ")
            .replace(';', " ")
            .chars()
            .take(240)
            .collect();
        fields.push((label.into(), field));
        if fields.len() == 20 {
            break;
        }
    }
    Ok(Preview {
        title: name,
        content: Content::Lines(fields),
        image,
    })
}
fn photo(value: &str) -> Option<ImageThumbnail> {
    let data = value.split_once(";base64,").map_or(value, |(_, s)| s);
    let bytes = STANDARD.decode(data).ok()?;
    let fmt = image::guess_format(&bytes).ok()?;
    if !matches!(
        fmt,
        image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP
    ) {
        return None;
    }
    ImageThumbnail::generate_with_limits(
        &bytes,
        None,
        240,
        240,
        little_clip_core::item::raster_preview_limits(),
    )
}
fn html(text: &str) -> Result<Preview, String> {
    use crate::html_preview::{Block, parse};
    let mut rows = Vec::new();
    for block in parse(text, |_| None)?.into_iter().take(128) {
        let (k, v) = match block {
            Block::Heading(_, s) => ("#", s),
            Block::Text(s) => ("", s),
            Block::Image(_, s) => ("Image", s),
        };
        rows.push((k.into(), v.chars().take(900).collect()));
    }
    // Retain only small pages for optional offline layout. Passive views
    // use the inert, size-limited excerpt regardless of browser availability.
    let source = (text.len() <= 256 * 1024).then(|| text.into());
    Ok(Preview::new("HTML · offline", Content::Html(rows, source)))
}
fn playlist(ext: &str, text: &str) -> Result<Preview, String> {
    if matches!(ext, "m3u" | "m3u8")
        && let Some(report) = crate::inspection::streaming::hls(text)?
    {
        return Ok(Preview::new(
            report.title.clone(),
            Content::Inspection(Box::new(report)),
        ));
    }
    let tracks = match ext {
        "xspf" => xspf(text)?,
        "asx" => asx(text)?,
        "pls" => pls(text),
        _ => m3u(text),
    };
    if tracks.is_empty() {
        return Err("No playlist entries found".into());
    }
    Ok(Preview::new(
        format!("Playlist · {} entries", tracks.len()),
        Content::Playlist(tracks),
    ))
}
fn track(src: &str, label: Option<&str>) -> Track {
    let label = label
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(src.rsplit('/').next().unwrap_or(src));
    Track {
        source: src.into(),
        label: label.chars().take(160).collect(),
        number: None,
        span: None,
    }
}
fn m3u(text: &str) -> Vec<Track> {
    let mut title = None;
    text.lines()
        .map(str::trim)
        .filter_map(|line| {
            if let Some(info) = line.strip_prefix("#EXTINF:") {
                title = info.split_once(',').map(|(_, t)| t)
            }
            (!line.starts_with('#') && !line.is_empty()).then(|| track(line, title.take()))
        })
        .take(512)
        .collect()
}
fn pls(text: &str) -> Vec<Track> {
    let mut entries = std::collections::BTreeMap::new();
    for (key, value) in text.lines().filter_map(|s| s.split_once('=')).take(4096) {
        let key = key.trim().to_ascii_lowercase();
        let Some((kind, index)) = key
            .find(|c: char| c.is_ascii_digit())
            .map(|i| key.split_at(i))
        else {
            continue;
        };
        let Ok(index) = index.parse::<usize>() else {
            continue;
        };
        let pair = entries.entry(index).or_insert(("", None));
        match kind {
            "file" => pair.0 = value.trim(),
            "title" => pair.1 = Some(value.trim()),
            _ => (),
        }
    }
    entries
        .into_values()
        .filter(|(s, _)| !s.is_empty())
        .take(512)
        .map(|(s, t)| track(s, t))
        .collect()
}
fn playlist_xml(text: &str) -> Result<roxmltree::Document<'_>, String> {
    little_clip_core::xml_content::validate(text.as_bytes(), 100_000, 128)?;
    roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            nodes_limit: 50000,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())
}

// ASX uses several REF elements for alternate encodings of the same entry.
// Do not follow nested playlists or interpret paths relative to a remote base.
fn asx(text: &str) -> Result<Vec<Track>, String> {
    let doc = playlist_xml(text)?;
    let root = doc.root_element();
    let named = |node: roxmltree::Node, key: &str| node.tag_name().name().eq_ignore_ascii_case(key);
    if !named(root, "asx") || root.descendants().any(|n| named(n, "base")) {
        return Err("Expected an ASX playlist without a base redirect".into());
    }
    Ok(root
        .descendants()
        .filter(|&n| named(n, "entry"))
        .filter_map(|node| {
            let child = |key| node.children().find(|&n| named(n, key));
            let src = child("ref")?
                .attributes()
                .find(|a| a.name().eq_ignore_ascii_case("href"))?
                .value()
                .trim();
            let path = percent_encoding::percent_decode_str(src)
                .decode_utf8()
                .ok()?;
            let title = child("title").and_then(|n| n.text());
            (!path.is_empty()).then(|| track(&path, title))
        })
        .take(512)
        .collect())
}

fn xspf(text: &str) -> Result<Vec<Track>, String> {
    let doc = playlist_xml(text)?;
    Ok(doc
        .descendants()
        .filter(|n| n.tag_name().name() == "track")
        .filter_map(|node| {
            let field = |name: &str| {
                node.children()
                    .find(|n| n.tag_name().name() == name)
                    .and_then(|n| n.text())
            };
            let path = percent_encoding::percent_decode_str(field("location")?)
                .decode_utf8()
                .ok()?;
            Some(track(&path, field("title")))
        })
        .take(512)
        .collect())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contact_name_is_present_even_when_the_host_uses_the_filename() {
        let preview = contact("BEGIN:VCARD\nFN:Harbor Office\nEND:VCARD", true).unwrap();
        let Content::Lines(fields) = preview.content else {
            panic!()
        };
        assert_eq!(fields[0].1, "Harbor Office");
    }

    #[test]
    fn asx_entries_use_first_reference_and_never_expand_redirects() {
        let xml = r#"<ASX version="3.0"><ENTRY><Title>A &amp; B</Title><REF HREF="audio/a%20b.wav"/><ref href="alternate.wav"/></ENTRY><entryref href="more.asx"/></ASX>"#;
        let tracks = asx(xml).unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].source, "audio/a b.wav");
        assert_eq!(tracks[0].label, "A & B");
        assert!(asx(r#"<asx><base href="https://example.org/"/></asx>"#).is_err());
        assert!(asx("<playlist/>").is_err());
    }

    #[test]
    fn drive_pointers_use_only_explicit_safe_web_addresses() {
        for extension in ["gdoc", "gsheet", "gslides", "gdraw", "gform"] {
            let path = format!("Cloud.{extension}");
            let preview = parse(Path::new(&path), br#"{"url":"https://docs.google.com/document/d/example/edit","email":"private@example.org"}"#).unwrap();
            assert_eq!(preview.title, "docs.google.com");
            assert!(matches!(preview.content,Content::Link(link) if !link.contains("private")));
            assert!(parse(Path::new(&path), br#"{"url":"file:///tmp/example"}"#).is_err());
            assert!(parse(Path::new(&path), br#"{"doc_id":"no-link"}"#).is_err());
        }
    }

    #[test]
    fn references_are_inert() {
        let page = html("<h1>Test</h1><script>unsafe()</script><p>Page</p>").unwrap();
        assert!(matches!(page.content,Content::Html(r, Some(_)) if r.len()==2 && r[0].1=="Test"));
        assert!(shortcut(Some("file:///etc/passwd")).is_err());
        assert!(shortcut(Some("https://user:pass@example.com")).is_err());
        assert_eq!(
            contact("BEGIN:VCARD\nFN:Har\n bor\nTEL:12\nEND:VCARD", true)
                .unwrap()
                .title,
            "Harbor"
        );
        assert_eq!(m3u("#EXTM3U\n#EXTINF:3,Song\nsong.wav")[0].label, "Song");
        assert_eq!(pls("Title1=Song\nFile1=song.wav")[0].label, "Song");
        assert_eq!(
            xspf("<playlist><track><location>a%20b.mp3</location></track></playlist>").unwrap()[0]
                .source,
            "a b.mp3"
        );
    }
}
