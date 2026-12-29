//! Saved artwork and layout projections from isolated, read-only document readers.
use super::{AtomicBool, File, ImageThumbnail, Inspection, Report, Visual, sandbox};
use serde::Deserialize;
use std::io::Cursor;

#[derive(Deserialize)]
struct Packet {
    title: String,
    summary: String,
    rows: Vec<(String, String, String, Element)>,
    sheets: Vec<String>,
    previews: Vec<(usize, usize)>,
    limited: bool,
}

#[derive(Deserialize)]
pub struct Element {
    pub sheet: Option<usize>,
    pub bounds: Option<[f32; 4]>,
    pub color: Option<[u8; 3]>,
}

pub struct Artwork {
    pub elements: Vec<Element>,
    pub sheets: Vec<String>,
    pub previews: Vec<(usize, ImageThumbnail)>,
}
impl Artwork {
    pub(super) fn heap_bytes(&self) -> usize {
        self.elements.capacity() * size_of::<Element>()
            + self.sheets.iter().map(String::capacity).sum::<usize>()
            + self
                .previews
                .iter()
                .map(|(_, p)| p.premultiplied_rgba.capacity())
                .sum::<usize>()
    }
}

pub(super) fn thumbnail(bytes: &[u8]) -> Option<ImageThumbnail> {
    let format = image::guess_format(bytes).ok()?;
    if !matches!(
        format,
        image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP
    ) {
        return None;
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96 << 20);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let img = if img.width().max(img.height()) > 1440 {
        img.thumbnail(1440, 1440)
    } else {
        img
    };
    Some(ImageThumbnail::from_rgba(img.into_rgba8()))
}

pub(super) fn saved_model(
    file: &mut File,
    ext: &str,
    cancel: &AtomicBool,
) -> Result<Inspection, String> {
    use little_clip_core::model3d::saved;
    let bytes = super::bytes(file, saved::MAX_BYTES as u64)?;
    let path = std::path::PathBuf::from("model").with_extension(ext);
    let preview = saved::read(&path, &bytes, cancel)?;
    let mut report = Report::new(preview.title);
    report.summary = preview.notes.join(" · ");
    for (key, value) in preview.details {
        if !report.row(key, value, "") {
            break;
        }
    }
    if let Some(image) = &preview.image {
        let elements = report
            .rows
            .iter()
            .map(|_| Element {
                sheet: Some(0),
                bounds: None,
                color: None,
            })
            .collect();
        report.visual = Visual::Artwork(Box::new(Artwork {
            elements,
            sheets: vec!["Saved preview".into()],
            previews: vec![(0, image.clone())],
        }));
    }
    Ok(Inspection {
        report,
        image: preview.image,
    })
}

pub(super) fn read(file: &File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    let script = match ext {
        "dpx" => concat!(include_str!("artwork_packet.py"), include_str!("film.py")),
        "drm" => concat!(include_str!("artwork_packet.py"), include_str!("dreams.py")),
        _ => concat!(
            include_str!("artwork_packet.py"),
            include_str!("artwork.py")
        ),
    };
    let result = sandbox::run(file, script, &[ext.to_owned()], true, cancel)?;
    decode(&result, cancel)
}

pub(super) fn decode(result: &[u8], cancel: &AtomicBool) -> Result<Inspection, String> {
    let split = result
        .iter()
        .position(|b| *b == b'\n')
        .ok_or("Missing layout data")?;
    let data: Packet = serde_json::from_slice(&result[..split]).map_err(|e| e.to_string())?;
    let mut report = Report::new(data.title);
    report.summary = data.summary;
    report.limited = data.limited;
    let mut artwork = Artwork {
        elements: vec![],
        sheets: data.sheets,
        previews: vec![],
    };
    for (name, value, detail, elem) in data.rows {
        if value == "Linked asset" {
            report.media_reference(&name);
        }
        if !report.row(name, value, detail) {
            break;
        }
        artwork.elements.push(elem);
    }
    if report.rows.is_empty() {
        return Err("Missing artwork metadata".into());
    }
    let mut images = &result[split + 1..];
    let mut budget = 24 << 20;
    for (sheet, len) in data.previews {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("Artwork preview cancelled".into());
        }
        let (raw, rest) = images
            .split_at_checked(len)
            .ok_or("Short artwork preview")?;
        images = rest;
        if let Some(image) = thumbnail(raw) {
            if image.premultiplied_rgba.len() > budget {
                report.limited = true;
                break;
            }
            budget -= image.premultiplied_rgba.len();
            artwork.previews.push((sheet, image));
        } else {
            report.limited = true;
        }
    }
    let image = artwork.previews.first().map(|(_, p)| p.clone());
    if image.is_some() || artwork.elements.iter().any(|e| e.bounds.is_some()) {
        report.visual = Visual::Artwork(Box::new(artwork));
    }
    Ok(Inspection { report, image })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> File {
        File::open(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(name),
        )
        .unwrap()
    }

    #[test]
    #[ignore = "uses the isolated DPX reader and FFmpeg"]
    fn dpx_exposes_timecode_colorimetry_and_film_edge_code() {
        let stopped = AtomicBool::new(false);
        let doc = read(&fixture("bars.dpx"), "dpx", &stopped).unwrap();
        assert!(doc.image.is_some());
        assert!(doc.report.summary.contains("10 bit · 01:00:02:19"));
        assert!(
            doc.report
                .rows
                .iter()
                .any(|r| r.name == "Film edge code" && r.value.contains("345678"))
        );
        assert!(doc.report.rows.iter().any(|r| r.detail.contains("BT.709")));
        assert!(read(&fixture("harbor.pxm"), "dpx", &stopped).is_err());
    }

    #[test]
    #[ignore = "uses the isolated Dreams reader"]
    fn dreams_requires_the_container_and_a_complete_crc_checked_image() {
        use std::io::Write;
        let stopped = AtomicBool::new(false);
        let mut input = fixture("embedded-preview.drm");
        let doc = read(&input, "drm", &stopped).unwrap();
        assert!(doc.image.is_some() && doc.report.limited);
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut input, &mut bytes).unwrap();
        bytes[65536 + 64] ^= 1;
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(&bytes).unwrap();
        assert!(
            read(file.as_file(), "drm", &stopped)
                .unwrap()
                .image
                .is_none()
        );
        assert!(read(&fixture("harbor.afdesign"), "drm", &stopped).is_err());
    }
}
