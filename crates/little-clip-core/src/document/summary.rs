//! Small, passive reader for the interval before the paginated preview arrives.
//! Never follow links, draw shapes, invoke converters, or enumerate attachments.
use crate::{
    ImageThumbnail, compound,
    file_source::{ReadCheck, read_held_snapshot},
    zip_content,
};
use std::{
    fs::File,
    io::Cursor,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// Content saved in the source document, independent of rendered page numbers.
pub struct OfficeSummary {
    /// A saved raster thumbnail when the package contains one.
    pub thumbnail: Option<ImageThumbnail>,
    /// Bounded text from the body or saved properties.
    pub excerpt: String,
    /// Describes the origin of the text.
    pub label: &'static str,
}

/// Reads only small, known members of a pinned Office document on a worker.
/// Returns no summary for changed, cancelled or unrecognized input. In all
/// cases the ordinary document conversion remains authoritative.
pub fn office_summary(path: &Path, cancel: &AtomicBool) -> Option<OfficeSummary> {
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let format = super::formats::identify(path)?;
    let (mut input, source) = ReadCheck::default().open(path, None, cancel).ok()?;
    let summary = match format.extension {
        "rtf" => OfficeSummary {
            thumbnail: None,
            excerpt: flat_rtf(&read_held_snapshot(&mut input, 64 << 10).ok()?.0)?,
            label: "Document excerpt",
        },
        "doc" | "ppt" | "pps" => {
            let (bytes, _) = read_held_snapshot(&mut input, 16 << 20).ok()?;
            OfficeSummary {
                thumbnail: None,
                excerpt: saved_properties(&bytes, format.extension == "doc")?,
                label: "Saved properties",
            }
        }
        ext => {
            format.check_file(&input).ok()?;
            package(input.try_clone().ok()?, ext, cancel)?
        }
    };
    source.check_file(&input).ok()?;
    (!cancel.load(Ordering::Relaxed)
        && (summary.thumbnail.is_some() || !summary.excerpt.is_empty()))
    .then_some(summary)
}

fn package(input: File, ext: &str, cancel: &AtomicBool) -> Option<OfficeSummary> {
    let mut archive = zip_content::archive_file(input, 64 << 20).ok()?;
    let (body, label) = match ext {
        "odt" | "ott" | "odg" | "otg" | "odp" | "otp" => ("content.xml", "Document excerpt"),
        "docx" | "docm" | "dotx" | "dotm" => ("word/document.xml", "Document excerpt"),
        _ => ("ppt/slides/slide1.xml", "Slide excerpt"),
    };
    if !archive.by_name(body).is_ok_and(|member| member.is_file()) {
        return None;
    }
    let thumbnail = [
        "Thumbnails/thumbnail.png",
        "docProps/thumbnail.jpeg",
        "docProps/thumbnail.jpg",
        "docProps/thumbnail.png",
    ]
    .into_iter()
    .find_map(|name| {
        let bytes = zip_content::entry(&mut archive, name, 1 << 20).ok()?;
        saved_thumbnail(&bytes)
    });
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let excerpt = zip_content::entry(&mut archive, body, 512 << 10)
        .ok()
        .and_then(|bytes| xml_excerpt(&bytes))
        .unwrap_or_default();
    Some(OfficeSummary {
        thumbnail,
        excerpt,
        label,
    })
}

fn saved_thumbnail(bytes: &[u8]) -> Option<ImageThumbnail> {
    let format = image::guess_format(bytes).ok()?;
    if !matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg) {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(16 << 20);
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let image = reader.decode().ok()?.thumbnail(256, 192);
    Some(ImageThumbnail::from_rgba(image.to_rgba8()))
}

fn xml_excerpt(bytes: &[u8]) -> Option<String> {
    let doc = roxmltree::Document::parse_with_options(
        std::str::from_utf8(bytes).ok()?,
        roxmltree::ParsingOptions {
            nodes_limit: 32_768,
            ..Default::default()
        },
    )
    .ok()?;
    let mut text = String::new();
    for node in doc.descendants() {
        if matches!(node.tag_name().name(), "p" | "h" | "br" | "tab" | "s") {
            text.push(' ');
        }
        if node.is_text() && matches!(node.parent()?.tag_name().name(), "t" | "p" | "h" | "span") {
            text.push_str(node.text()?);
        }
        if text.len() > 2048 {
            break;
        }
    }
    Some(compact(&text))
}

fn compact(text: &str) -> String {
    text.split_whitespace()
        .take(100)
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(400)
        .collect()
}

// Only literal ASCII runs and neutral controls. Nested groups, fields, binary
// data or codepages go straight to the isolated full renderer.
fn flat_rtf(bytes: &[u8]) -> Option<String> {
    let body = std::str::from_utf8(bytes)
        .ok()?
        .trim()
        .strip_prefix(r"{\rtf1")?
        .strip_suffix('}')?;
    if !body.is_ascii() || body.contains(['{', '}', '\0']) {
        return None;
    }
    let mut runs = body.split('\\');
    let mut text = runs.next()?.to_owned();
    for run in runs {
        let end = run
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(run.len());
        match &run[..end] {
            "par" | "line" | "tab" => text.push(' '),
            "ansi" | "b" | "b0" | "i" | "i0" | "ul" | "ul0" | "plain" | "pard" => {}
            _ => return None,
        }
        text.push_str(run[end..].strip_prefix(' ').unwrap_or(&run[end..]));
    }
    Some(compact(&text))
}

fn saved_properties(bytes: &[u8], word: bool) -> Option<String> {
    let mut doc = compound::Ole::open(Cursor::new(bytes)).ok()?;
    let name = if word {
        "WordDocument"
    } else {
        "PowerPoint Document"
    };
    if !doc.is_stream(name) {
        return None;
    }
    let properties = compound::stream(&mut doc, compound::SUMMARY, 256 << 10)?;
    let mut parts = Vec::new();
    for (id, field) in compound::properties(&properties) {
        match id {
            2..=4 => parts.extend(compound::text(field)),
            15 if compound::u32_at(field, 0) == Some(3) => {
                if let Some(words @ 1..=0x7fff_ffff) = compound::u32_at(field, 4) {
                    parts.push(format!("{words} words"));
                }
            }
            _ => {}
        }
    }
    Some(compact(&parts.join(" · ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_text_is_bounded_and_cancellable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("document.docx");
        let mut doc = rdocx::Document::new();
        doc.add_paragraph("Market & square");
        doc.add_paragraph("A second line");
        let bytes = doc.to_bytes().unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let summary = office_summary(&path, &AtomicBool::new(false)).unwrap();
        assert_eq!(summary.excerpt, "Market & square A second line");
        assert!(office_summary(&path, &AtomicBool::new(true)).is_none());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let large = format!("<document><p>{}</p></document>", "🌱".repeat(3000));
        assert_eq!(xml_excerpt(large.as_bytes()).unwrap().chars().count(), 400);
        assert!(
            xml_excerpt(br#"<!DOCTYPE x [<!ENTITY e SYSTEM "file:///tmp/private">]><p>&e;</p>"#)
                .is_none()
        );
    }

    #[test]
    fn flat_rtf_declines_objects_destinations_and_encodings() {
        assert_eq!(
            flat_rtf(br"{\rtf1\ansi\b Pier 4\b0\par Boarding}").as_deref(),
            Some("Pier 4 Boarding")
        );
        for input in [
            r"{\rtf1{\object embedded}}",
            r"{\rtf1\bin4 abc}",
            r"{\rtf1\v hidden}",
            r"{\rtf1\'bd}",
        ] {
            assert!(flat_rtf(input.as_bytes()).is_none());
        }
    }

    #[test]
    fn saved_picture_is_raster_only() {
        assert!(saved_thumbnail(br#"<svg width="1" height="1"/>"#).is_none());
        let mut png = Cursor::new(Vec::new());
        image::RgbImage::new(480, 320)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let thumbnail = saved_thumbnail(png.get_ref()).unwrap();
        assert_eq!(thumbnail.width, 256);
        assert!(thumbnail.height <= 192);
    }
}
