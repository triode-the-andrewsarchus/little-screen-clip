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

fn thumbnail(bytes: &[u8]) -> Option<ImageThumbnail> {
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

pub(super) fn read(file: &File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    let result = sandbox::run(
        file,
        include_str!("artwork.py"),
        &[ext.to_owned()],
        true,
        cancel,
    )?;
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
    report.visual = Visual::Artwork(Box::new(artwork));
    Ok(Inspection { report, image })
}
