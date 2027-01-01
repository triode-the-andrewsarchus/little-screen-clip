//! Small, passive reader for the interval before the paginated preview arrives.
//! Only bounded package data. Never access external resources, invoke
//! converters, or enumerate attachments.
pub(super) mod properties;
mod slides;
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
    /// A saved thumbnail or a bounded rendering of slide layouts.
    pub thumbnail: Option<ImageThumbnail>,
    /// Bounded text from the body or saved properties.
    pub excerpt: String,
    /// Describes the source of the displayed content.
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
        ext @ ("abw" | "rtf" | "vdx") => flat_document(&mut input, ext)?,
        ext @ ("doc" | "ppt" | "pps" | "vsd") => {
            let (bytes, _) = read_held_snapshot(&mut input, 16 << 20).ok()?;
            legacy(&bytes, ext)?
        }
        _ => package(input.try_clone().ok()?, format, cancel)?,
    };
    source.check_file(&input).ok()?;
    (!cancel.load(Ordering::Relaxed)
        && (summary.thumbnail.is_some() || !summary.excerpt.is_empty()))
    .then_some(summary)
}

fn flat_document(input: &mut File, ext: &str) -> Option<OfficeSummary> {
    let limit = match ext {
        "vdx" => 4 << 20,
        "abw" => 512 << 10,
        _ => 64 << 10,
    };
    let (bytes, _) = read_held_snapshot(input, limit).ok()?;
    let excerpt = match ext {
        "vdx" => {
            let doc = super::visio::drawing(&bytes).ok()?;
            let page = doc.descendants().find(|n| n.has_tag_name("Page"))?;
            excerpt(page, &["Text"])
        }
        "abw" => {
            let xml = super::isolated::abiword_xml(&bytes).ok()?;
            excerpt(xml.root_element(), &["c", "p"])
        }
        _ => compact(&flat_rtf(&bytes)?),
    };
    Some(OfficeSummary {
        thumbnail: None,
        excerpt,
        label: if ext == "vdx" {
            "Diagram excerpt"
        } else {
            "Document excerpt"
        },
    })
}

fn package(
    input: File,
    format: super::formats::Format,
    cancel: &AtomicBool,
) -> Option<OfficeSummary> {
    let mut archive = zip_content::archive_file(input, 64 << 20).ok()?;
    match format.package {
        super::formats::Package::Existing => (),
        super::formats::Package::MasterDocument => {
            super::isolated::check_master_archive(format, &mut archive, 512 << 10).ok()?;
        }
        _ => format.check_archive(&mut archive).ok()?,
    }
    let (body, label) = match format.extension {
        "odt" | "odm" | "ott" | "odg" | "otg" | "odp" | "otp" => {
            ("content.xml", "Document excerpt")
        }
        "docx" | "docm" | "dotx" | "dotm" => ("word/document.xml", "Document excerpt"),
        "vsdx" => ("visio/pages/page1.xml", "Diagram excerpt"),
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
        match image::guess_format(&bytes).ok()? {
            image::ImageFormat::Png | image::ImageFormat::Jpeg => saved_thumbnail(&bytes),
            _ => None,
        }
    });
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    if thumbnail.is_none() && body.starts_with("ppt/") {
        return slides::summary(&mut archive, cancel);
    }
    let excerpt = zip_content::entry(&mut archive, body, 512 << 10)
        .ok()
        .and_then(|bytes| xml_excerpt(&bytes))
        .unwrap_or_default();
    Some(OfficeSummary {
        label: if excerpt.is_empty() {
            "Saved thumbnail"
        } else {
            label
        },
        thumbnail,
        excerpt,
    })
}

fn saved_thumbnail(bytes: &[u8]) -> Option<ImageThumbnail> {
    let image = compound::decode_picture(bytes, 2048, 16 << 20)?.thumbnail(256, 192);
    Some(ImageThumbnail::from_rgba(image.to_rgba8()))
}

fn xml(bytes: &[u8]) -> Option<roxmltree::Document<'_>> {
    roxmltree::Document::parse_with_options(
        std::str::from_utf8(bytes).ok()?,
        roxmltree::ParsingOptions {
            nodes_limit: 32_768,
            ..Default::default()
        },
    )
    .ok()
}

fn xml_excerpt(bytes: &[u8]) -> Option<String> {
    let doc = xml(bytes)?;
    Some(excerpt(
        doc.root_element(),
        &["t", "p", "h", "span", "Text"],
    ))
}

fn excerpt(root: roxmltree::Node<'_, '_>, run_elements: &[&str]) -> String {
    compact(&run_text(root, run_elements, 2048))
}

fn run_text(root: roxmltree::Node<'_, '_>, run_elements: &[&str], limit: usize) -> String {
    let mut text = String::new();
    for node in root.descendants() {
        if matches!(
            node.tag_name().name(),
            "p" | "h" | "br" | "tab" | "s" | "Text"
        ) {
            text.push(' ');
        }
        if node.is_text()
            && node
                .parent()
                .is_some_and(|parent| run_elements.contains(&parent.tag_name().name()))
            && let Some(run) = node.text()
        {
            text.push_str(run);
        }
        if text.len() > limit {
            break;
        }
    }
    text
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
    Some(text)
}

fn legacy(bytes: &[u8], ext: &str) -> Option<OfficeSummary> {
    if ext == "vsd" {
        return saved_properties(&mut super::visio::binary(bytes).ok()?);
    }
    let word = ext == "doc";
    let mut doc = compound::Ole::open(Cursor::new(bytes)).ok()?;
    let name = if word {
        "WordDocument"
    } else {
        "PowerPoint Document"
    };
    if !doc.is_stream(name) {
        return None;
    }
    #[cfg(any(test, feature = "office-preview"))]
    if word
        && bytes.len() <= 256 << 10
        && let Ok(body) = anydoc::to_markdown_bytes(bytes, Some(anydoc::Format::Doc))
        && !body.trim().is_empty()
    {
        return Some(OfficeSummary {
            thumbnail: None,
            excerpt: compact(&body),
            label: "Document excerpt",
        });
    }
    saved_properties(&mut doc)
}

fn saved_properties(doc: &mut compound::Ole<'_>) -> Option<OfficeSummary> {
    // Office often stores an uncompressed preview alongside the title.
    let properties = compound::stream(doc, compound::SUMMARY, 2 << 20)?;
    let mut thumbnail = None;
    let mut parts = Vec::new();
    for (id, field) in compound::properties(&properties) {
        match id {
            2..=4 => parts.extend(compound::text(field)),
            17 => thumbnail = compound::clipboard_image(field, saved_thumbnail),
            15 if compound::u32_at(field, 0) == Some(3) => {
                if let Some(words @ 1..=0x7fff_ffff) = compound::u32_at(field, 4) {
                    parts.push(format!("{words} words"));
                }
            }
            _ => {}
        }
    }
    Some(OfficeSummary {
        label: if thumbnail.is_some() {
            "Saved preview"
        } else {
            "Saved properties"
        },
        thumbnail,
        excerpt: compact(&parts.join(" · ")),
    })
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
    fn legacy_slides_use_only_the_saved_bitmap_and_keep_properties_on_failure() {
        use std::io::Write;
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("slides.pps");
        let mut bmp = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(512, 288, image::Rgb([180, 51, 77]))
            .write_to(&mut bmp, image::ImageFormat::Bmp)
            .unwrap();
        // Clipboard format 8 stores the DIB without a BMP file header.
        let dib = &bmp.get_ref()[14..];
        let size = dib.len() as u32;
        let mut data = vec![0; 48];
        data[..2].copy_from_slice(&[0xfe, 0xff]);
        data[44..48].copy_from_slice(&48u32.to_le_bytes());
        for word in [
            56 + size,
            2,
            17,
            24,
            2,
            40 + size,
            71,
            8 + size,
            u32::MAX,
            8,
        ] {
            data.extend(word.to_le_bytes());
        }
        data.extend(dib);
        data.extend(30u32.to_le_bytes());
        data.extend(8u32.to_le_bytes());
        data.extend(b"Orchard\0");
        assert!(data.len() > 256 << 10);
        let read = |properties: &[u8]| {
            let mut cfb = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
            cfb.create_stream("PowerPoint Document")
                .unwrap()
                .write_all(b"slide")
                .unwrap();
            cfb.create_stream(compound::SUMMARY)
                .unwrap()
                .write_all(properties)
                .unwrap();
            std::fs::write(&file, cfb.into_inner().into_inner()).unwrap();
            office_summary(&file, &AtomicBool::new(false)).unwrap()
        };
        let summary = read(&data);
        assert_eq!(summary.excerpt, "Orchard");
        let image = summary.thumbnail.unwrap();
        assert_eq!((image.width, image.height), (256, 144));
        assert_eq!(&image.premultiplied_rgba[..4], &[180, 51, 77, 255]);
        // One byte beyond the thumbnail would include the next property.
        data[76..80].copy_from_slice(&(9 + size).to_le_bytes());
        let invalid = read(&data);
        assert!(invalid.thumbnail.is_none());
        assert_eq!(invalid.excerpt, "Orchard");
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
