//! Read-only artwork and layout projections shared by native and isolated readers.
mod dreams;
pub use dreams::dreams_blocks;
mod film;
pub use film::frame_dimensions;
mod layout;
pub use layout::{LayoutInfo, layout_info};
mod office;
pub use office::{WordPerfectHeader, wordperfect_header};
pub(super) mod vector;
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
    #[serde(default)]
    reading_order: Vec<usize>,
}

#[derive(Deserialize)]
pub struct Element {
    pub sheet: Option<usize>,
    pub bounds: Option<[f32; 4]>,
    pub color: Option<[u8; 3]>,
}

pub struct Artwork {
    /// Saved CAD/BIM document with properties and possibly multiple sheets.
    pub saved_model: bool,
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

/// Attach one saved image to every metadata row, or retain the header list if
/// the source has no usable preview.
pub(super) fn single(mut report: Report, sheet: &str, image: Option<ImageThumbnail>) -> Inspection {
    if let Some(picture) = &image {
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
            saved_model: false,
            sheets: vec![sheet.to_owned()],
            previews: vec![(0, picture.clone())],
        }));
    }
    Inspection { report, image }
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
    let (preview, saved) = saved::read_with_sheets(&path, &bytes, cancel)?;
    let mut report = Report::new(preview.title);
    report.summary = preview.notes.join(" · ");
    report.limited = saved.limited;
    for (key, value) in preview.details {
        if !report.row(key, value, "") {
            break;
        }
    }
    if !saved.images.is_empty() {
        let mut elements: Vec<_> = report
            .rows
            .iter()
            .map(|_| Element {
                sheet: None,
                bounds: None,
                color: None,
            })
            .collect();
        let mut sheets = Vec::new();
        let mut previews = Vec::new();
        for (index, (row, image)) in saved.images.into_iter().enumerate() {
            let label = if let Some(i) = row.filter(|&i| i < elements.len()) {
                elements[i].sheet = Some(index);
                let source = &report.rows[i];
                format!("{} · {}", source.name, source.value)
            } else {
                "Saved preview".into()
            };
            sheets.push(label);
            previews.push((index, image));
        }
        report.visual = Visual::Artwork(Box::new(Artwork {
            elements,
            saved_model: true,
            sheets,
            previews,
        }));
    }
    Ok(Inspection {
        report,
        image: preview.image,
    })
}

pub(super) fn read(file: &File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    let script = match ext {
        "dpx" => return film::read(file, cancel),
        "drm" => return dreams::read(file, cancel),
        "wpd" | "pages" | "key" => return office::read(file, ext, cancel),
        "sketch" | "idml" => return layout::read(file, ext, cancel),
        "clip" => concat!(
            include_str!("artwork_packet.py"),
            include_str!("artwork/clip.py")
        ),
        _ => return Err("Unsupported artwork type".into()),
    };
    let result = sandbox::run(file, script, &[], true, cancel)?;
    decode(&result, cancel)
}

pub(super) fn decode(result: &[u8], cancel: &AtomicBool) -> Result<Inspection, String> {
    let split = result
        .iter()
        .position(|b| *b == b'\n')
        .ok_or("Missing layout data")?;
    let data: Packet = serde_json::from_slice(&result[..split]).map_err(|e| e.to_string())?;
    let mut doc = Drawing::new(data.title);
    doc.report.summary = data.summary;
    doc.report.limited = data.limited;
    doc.art.sheets = data.sheets;
    for (name, value, detail, elem) in data.rows {
        if !doc.element(name, value, detail, elem) {
            break;
        }
    }
    doc.report.reading_order = data
        .reading_order
        .into_iter()
        .filter(|i| *i < doc.report.rows.len())
        .collect();
    let mut images = &result[split + 1..];
    for (sheet, len) in data.previews {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("Artwork preview cancelled".into());
        }
        let (raw, rest) = images
            .split_at_checked(len)
            .ok_or("Short artwork preview")?;
        images = rest;
        doc.preview(sheet, raw);
    }
    doc.finish()
}

/// Keep geometry aligned with accepted rows and share the image budget across
/// sheets, including readers which provide their own encoded previews.
struct Drawing {
    report: Report,
    art: Artwork,
    remaining: usize,
    encoded: usize,
}

impl Drawing {
    fn new(title: impl Into<String>) -> Self {
        Self {
            report: Report::new(title),
            art: Artwork {
                saved_model: false,
                elements: vec![],
                sheets: vec![],
                previews: vec![],
            },
            remaining: 24 << 20,
            encoded: 16 << 20,
        }
    }

    fn page(&mut self, name: impl Into<String>) -> Result<usize, String> {
        let index = self.art.sheets.len();
        if index >= 256 {
            return Err("Too many layout sheets".into());
        }
        let mut name = name.into();
        name.truncate(name.floor_char_boundary(512));
        name.shrink_to_fit();
        self.art.sheets.push(name);
        Ok(index)
    }

    fn row(
        &mut self,
        name: impl Into<String>,
        value: impl Into<String>,
        detail: impl Into<String>,
        sheet: Option<usize>,
    ) -> bool {
        self.element(
            name,
            value,
            detail,
            Element {
                sheet,
                bounds: None,
                color: None,
            },
        )
    }

    fn element(
        &mut self,
        name: impl Into<String>,
        value: impl Into<String>,
        detail: impl Into<String>,
        mut elem: Element,
    ) -> bool {
        if elem
            .bounds
            .is_some_and(|bounds| bounds.iter().any(|v| !v.is_finite() || v.abs() > 1e8))
        {
            self.report.limited = true;
            elem.bounds = None;
        }
        let (name, value) = (name.into(), value.into());
        if value == "Linked asset" {
            self.report.media_reference(&name);
        }
        if !self.report.row(name, value, detail) {
            return false;
        }
        self.art.elements.push(elem);
        true
    }

    fn preview(&mut self, sheet: usize, raw: &[u8]) {
        if self.art.previews.len() >= 12 || raw.len() > self.encoded || self.remaining == 0 {
            self.report.limited = true;
            return;
        }
        self.encoded -= raw.len();
        if let Some(image) = thumbnail(raw) {
            self.bitmap(sheet, image);
        } else {
            self.report.limited = true;
        }
    }

    fn bitmap(&mut self, sheet: usize, image: ImageThumbnail) {
        if self.art.previews.len() < 12 && image.premultiplied_rgba.len() <= self.remaining {
            self.remaining -= image.premultiplied_rgba.len();
            self.art.previews.push((sheet, image));
        } else {
            self.report.limited = true;
        }
    }

    fn finish(mut self) -> Result<Inspection, String> {
        if self.report.rows.is_empty() {
            return Err("Missing artwork metadata".into());
        }
        let image = self.art.previews.first().map(|(_, p)| p.clone());
        if image.is_some() || self.art.elements.iter().any(|e| e.bounds.is_some()) {
            self.report.visual = Visual::Artwork(Box::new(self.art));
        }
        Ok(Inspection {
            report: self.report,
            image,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspection::fixture;
    use std::io::Write;

    fn iwork_sample(index: &str, contents: &str) -> tempfile::NamedTempFile {
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut zip = zip::ZipWriter::new(file.as_file());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(index, options).unwrap();
        zip.write_all(contents.as_bytes()).unwrap();
        let mut image = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(6, 3)
            .write_to(&mut image, image::ImageFormat::Jpeg)
            .unwrap();
        zip.start_file("QuickLook/Thumbnail.jpg", options).unwrap();
        zip.write_all(image.get_ref()).unwrap();
        zip.finish().unwrap();
        file
    }

    #[test]
    #[ignore = "uses the isolated libetonyek importers"]
    fn iwork_joins_spans_and_preserves_blank_slide_positions() {
        let stopped = AtomicBool::new(false);
        let pages = iwork_sample(
            "index.xml",
            r#"<?xml version="1.0"?>
            <sl:document xmlns:sl="http://developer.apple.com/namespaces/sl"
             xmlns:sf="http://developer.apple.com/namespaces/sf" sl:version="92008102400">
             <sf:text-storage sf:kind="body"><sf:text-body>
             <sf:p>City <sf:span>tiles</sf:span></sf:p>
             </sf:text-body></sf:text-storage></sl:document>"#,
        );
        let doc = read(pages.as_file(), "pages", &stopped).unwrap();
        assert!(doc.image.is_some());
        assert!(
            doc.report
                .rows
                .iter()
                .any(|r| { r.name == "Paragraph 1" && r.detail == "City tiles" })
        );
        assert!(read(pages.as_file(), "key", &stopped).is_err());

        let keynote = iwork_sample(
            "index.apxl",
            r#"<?xml version="1.0"?>
            <key:presentation xmlns:key="http://developer.apple.com/namespaces/keynote2"
             key:version="92008102400"><key:slide-list><key:slide/><key:slide/>
             </key:slide-list></key:presentation>"#,
        );
        let doc = read(keynote.as_file(), "key", &stopped).unwrap();
        assert!(doc.image.is_some());
        assert!(doc.report.summary.ends_with("2 slides"));
        assert!(
            doc.report
                .rows
                .iter()
                .any(|r| r.name == "Slide 2" && r.detail.is_empty())
        );
    }

    #[test]
    #[ignore = "uses the isolated office reader"]
    fn keynote_requires_a_valid_presentation_before_showing_saved_art() {
        let stopped = AtomicBool::new(false);
        let file = iwork_sample("Index/Document.iwa", "invalid");
        assert!(read(file.as_file(), "key", &stopped).is_err());
        let mut unrelated = tempfile::NamedTempFile::new().unwrap();
        unrelated
            .write_all(b"-----BEGIN PRIVATE KEY-----\nSample")
            .unwrap();
        assert!(read(unrelated.as_file(), "key", &stopped).is_err());
    }

    #[test]
    fn wordperfect_sort_version_requires_a_valid_unencrypted_header() {
        let mut file = tempfile::tempfile().unwrap();
        let header = b"\xffWPC\x10\0\0\0\x01\x2c\x02\x02\0\0\0\0";
        file.write_all(header).unwrap();
        assert_eq!(
            wordperfect_header(&file, 16).unwrap().unwrap().version,
            "2.2"
        );
        assert!(wordperfect_header(&file, 12).is_err());
        std::os::unix::fs::FileExt::write_all_at(&file, &[1], 12).unwrap();
        assert!(wordperfect_header(&file, 16).is_err());
    }

    #[test]
    #[ignore = "uses the isolated libwpd importer"]
    fn wordperfect_reports_version_body_and_character_style() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(b"\xffWPC\x10\0\0\0\x01\x2c\x02\x02\0\0\0\0First sample\r")
            .unwrap();
        let doc = read(file.as_file(), "wpd", &AtomicBool::new(false)).unwrap();
        assert!(doc.report.summary.starts_with("WPC 2.2"));
        assert!(doc.report.rows.iter().any(|r| r.detail == "First sample"));
        assert!(doc.report.rows.iter().any(|r| r.name == "Character style"));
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
    fn dreams_requires_the_container_and_a_complete_crc_checked_image() {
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
