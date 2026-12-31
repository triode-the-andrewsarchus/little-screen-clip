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
    /// A saved raster thumbnail or clearly labelled presentation theme colors.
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
        "rtf" => OfficeSummary {
            thumbnail: None,
            excerpt: flat_rtf(&read_held_snapshot(&mut input, 64 << 10).ok()?.0)?,
            label: "Document excerpt",
        },
        "doc" | "ppt" | "pps" => {
            let (bytes, _) = read_held_snapshot(&mut input, 16 << 20).ok()?;
            legacy(&bytes, format.extension == "doc")?
        }
        _ => package(input.try_clone().ok()?, format, cancel)?,
    };
    source.check_file(&input).ok()?;
    (!cancel.load(Ordering::Relaxed)
        && (summary.thumbnail.is_some() || !summary.excerpt.is_empty()))
    .then_some(summary)
}

fn package(
    input: File,
    format: super::formats::Format,
    cancel: &AtomicBool,
) -> Option<OfficeSummary> {
    let mut archive = zip_content::archive_file(input, 64 << 20).ok()?;
    if !matches!(format.package, super::formats::Package::Existing) {
        format.check_archive(&mut archive).ok()?;
    }
    let (body, label) = match format.extension {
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
        match image::guess_format(&bytes).ok()? {
            image::ImageFormat::Png | image::ImageFormat::Jpeg => saved_thumbnail(&bytes),
            _ => None,
        }
    });
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let excerpt = zip_content::entry(&mut archive, body, 512 << 10)
        .ok()
        .and_then(|bytes| xml_excerpt(&bytes))
        .unwrap_or_default();
    if thumbnail.is_none() && excerpt.is_empty() && body.starts_with("ppt/") {
        return presentation_theme(&mut archive);
    }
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

// Template slides often contain only placeholder boxes. Show the actual saved
// palette in that case, without treating it as a rendering of the slide.
fn presentation_theme(archive: &mut zip::ZipArchive<File>) -> Option<OfficeSummary> {
    let theme = zip_content::entry(archive, "ppt/theme/theme1.xml", 256 << 10).ok()?;
    let thumbnail = theme_accents(&theme)?;
    let excerpt = zip_content::entry(archive, "docProps/core.xml", 64 << 10)
        .ok()
        .and_then(|bytes| {
            let doc = xml(&bytes)?;
            let title = doc.descendants().find(|node| node.has_tag_name("title"))?;
            Some(compact(title.text()?))
        })
        .unwrap_or_default();
    Some(OfficeSummary {
        thumbnail: Some(thumbnail),
        excerpt,
        label: "Theme accents",
    })
}

fn theme_accents(bytes: &[u8]) -> Option<ImageThumbnail> {
    let doc = xml(bytes)?;
    let scheme = doc.descendants().find(|n| n.has_tag_name("clrScheme"))?;
    let mut colors = Vec::with_capacity(6);
    for tag in [
        "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    ] {
        let node = scheme.children().find(|n| n.has_tag_name(tag))?;
        let rgb = node.children().find(|n| n.has_tag_name("srgbClr"))?;
        let hex = rgb.attribute("val").filter(|s| s.len() == 6)?;
        let (r, g, b, _) = crate::color::parse_hex_color_rgba_strict(hex)?;
        colors.push(image::Rgba([r, g, b, 255]));
    }
    Some(ImageThumbnail::from_rgba(image::RgbaImage::from_fn(
        144,
        32,
        |x, _| colors[x as usize / 24],
    )))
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

fn legacy(bytes: &[u8], word: bool) -> Option<OfficeSummary> {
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
    // Office often stores an uncompressed slide bitmap alongside the title.
    let properties = compound::stream(&mut doc, compound::SUMMARY, 2 << 20)?;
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
    fn template_colors_require_six_direct_rgb_accents_in_theme_order() {
        let mut scheme = String::from("<clrScheme>");
        for i in (1..=6).rev() {
            scheme.push_str(&format!(
                r#"<accent{i}><srgbClr val="A0F00{i}"/></accent{i}>"#
            ));
        }
        scheme.push_str("</clrScheme>");
        let image = theme_accents(scheme.as_bytes()).unwrap();
        assert_eq!(&image.premultiplied_rgba[..4], &[160, 240, 1, 255]);
        assert_eq!(&image.premultiplied_rgba[480..484], &[160, 240, 6, 255]);
        assert!(theme_accents(scheme.replace("A0F003", "auto").as_bytes()).is_none());
        assert!(theme_accents(b"<clrScheme/>").is_none());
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
