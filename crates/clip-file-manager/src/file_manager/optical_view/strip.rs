//! Passive reads share the inspector's sample grid and display transfer.
//! Only a mask needs its complete drawing. Never retain clipboard bytes here.
use super::{Media, Preview, ReadCheck, Target, Viewer};
use clip_file_formats::reference::{self, Content};
use egui::ColorImage;
use little_clip_core::ImageThumbnail;
use std::{
    fs::File,
    io::Seek,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

impl Preview {
    fn images(self) -> Vec<(&'static str, ColorImage)> {
        match self {
            Self::Field(raster) => raster
                .pages
                .into_iter()
                .map(|p| (p.name, p.image))
                .collect(),
            Self::Capture(contact) => contact
                .frames
                .into_iter()
                .flatten()
                .map(|t| ("First exposure", t.image))
                .collect(),
            Self::Input(thumb) => vec![("Saved preview", thumb.image)],
            Self::Description => vec![],
        }
    }
}

fn read(
    file: &mut File,
    kind: Media,
    target: Target,
    cancel: &AtomicBool,
) -> Result<(String, Preview), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled optical preview.".into());
    }
    file.rewind().map_err(|e| e.to_string())?;
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    let result = Viewer::read(file, length, kind, target, cancel)?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled optical preview.".into());
    }
    Ok(result)
}

/// Canvas owns and rechecks this descriptor. Keep just one display plane.
pub(in crate::file_manager) fn cover(
    file: &mut File,
    kind: Media,
    edge: u32,
    cancel: &AtomicBool,
) -> Result<(String, Option<ColorImage>), String> {
    let (description, preview) = read(file, kind, Target::Canvas(edge as usize), cancel)?;
    Ok((description, preview.images().pop().map(|(_, image)| image)))
}

pub(in crate::file_manager) fn strip(
    path: &Path,
    kind: Media,
    cancel: &AtomicBool,
) -> Result<reference::Preview, String> {
    let (mut file, source) = ReadCheck::default().open(path, None, cancel)?;
    let preview = read_strip(&mut file, kind, cancel)?;
    source.check_file(&file)?;
    Ok(preview)
}

pub(in crate::file_manager) fn read_strip(
    file: &mut File,
    kind: Media,
    cancel: &AtomicBool,
) -> Result<reference::Preview, String> {
    let (description, preview) = read(file, kind, Target::Strip, cancel)?;
    let images = preview.images();
    let mut rows = vec![];
    if !images.is_empty() {
        rows.push((
            "#".into(),
            images
                .iter()
                .map(|(name, _)| *name)
                .collect::<Vec<_>>()
                .join("  /  "),
        ));
    }
    // Keep the adaptive-mask warning visible even in a short row.
    if kind == Media::Mask && images.is_empty() {
        rows.push(("".into(), "Needs an input spectrum".into()));
    }
    let mut parts = description.split(" · ");
    while let Some(first) = parts.next() {
        let mut line = first.to_owned();
        for part in parts.by_ref().take(2) {
            line.push_str(" · ");
            line.push_str(part);
        }
        rows.push(("".into(), line));
    }
    Ok(reference::Preview {
        title: format!("Optical {}", kind.details().0),
        content: Content::Lines(rows),
        image: montage(&images),
    })
}

// All planes of one field have identical dimensions. A capture or bench
// contributes just one picture. The source pixels are already premultiplied.
fn montage(images: &[(&str, ColorImage)]) -> Option<ImageThumbnail> {
    let (_, first) = images.first()?;
    let width = first.width() * images.len();
    let height = first.height();
    let mut bytes = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for (_, image) in images {
            let start = y * first.width();
            for pixel in &image.pixels()[start..start + first.width()] {
                bytes.extend_from_slice(&pixel.to_array());
            }
        }
    }
    Some(ImageThumbnail {
        width: width as u32,
        height: height as u32,
        premultiplied_rgba: bytes,
    })
}
