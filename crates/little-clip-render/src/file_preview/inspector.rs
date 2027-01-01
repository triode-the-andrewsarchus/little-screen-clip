//! Use the same signature rules and passive strip readers as Files. Never
//! retain an inspection's paging handles, decoded frame stack or file indexes.
use super::{Preview, Summary, raster};
use clip_file_formats::inspection::{self, Inspection, Report, Visual, probe, visual};
use little_clip_core::{ImageThumbnail, file_format::inspection_extension, file_source::ReadCheck};
use std::{
    borrow::Cow,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

#[cfg(test)]
mod tests;

pub(super) fn candidate(path: &Path) -> bool {
    inspection_extension(path).is_some() || probe::candidate(path)
}

pub(super) fn load(path: &Path, cancel: &AtomicBool) -> Option<Preview> {
    let (mut file, source) = ReadCheck::default().open(path, None, cancel).ok()?;
    let tag = probe::recognize(&file, path, cancel)
        .map(Cow::Borrowed)
        .or_else(|| inspection_extension(path))?;
    // Copying one file does not authorize discovery of referenced assets.
    let inspection = if tag.starts_with("boot-") {
        inspection::boot::preview(&mut file, &tag, cancel)
    } else {
        inspection::read_strip(&mut file, &tag, cancel)
    }
    .ok()?;
    source.check_file(&file).ok()?;
    (!cancel.load(Ordering::Relaxed)).then(|| summarize(inspection))
}

pub(super) fn summarize(Inspection { mut report, image }: Inspection) -> Preview {
    // Prefer real artwork, an actual page or a saved frame. Pick a visible
    // frame if an animation happens to start fully transparent.
    let image = match &report.visual {
        Visual::Frames(frames) if frames.count > 1 => image.and_then(|mut poster| {
            let stride = poster.premultiplied_rgba.len();
            if stride == 0 {
                return None;
            }
            if let Some(pixels) = frames
                .pixels
                .chunks_exact(stride)
                .find(|pixels| pixels.chunks_exact(4).any(|px| px[3] != 0))
            {
                poster.premultiplied_rgba.copy_from_slice(pixels);
                Some(poster)
            } else {
                None
            }
        }),
        _ => image,
    };
    if let Some(thumb) = image.and_then(|img| raster::fitted(img, true)) {
        return Preview::thumbnail(thumb);
    }
    let mut card = Summary::new(&report.title, &report.summary);
    if let Some(thumb) = illustration(&mut report.visual, &mut card) {
        return Preview::thumbnail(thumb);
    }
    add_rows(&mut card, &report);
    Preview::Summary(card)
}

fn add_rows(card: &mut Summary, report: &Report) {
    let row = |r: &inspection::Row| {
        card.row(
            &r.name,
            if r.value.is_empty() {
                &r.detail
            } else {
                &r.value
            },
        );
    };
    if !report.reading_order.is_empty() {
        report
            .reading_order
            .iter()
            .filter_map(|&i| report.rows.get(i))
            .take(6)
            .for_each(row);
    } else if matches!(report.visual, Visual::Timeline { .. }) {
        let timed = report.rows.iter().filter(|r| r.span.is_some());
        let facts = report.rows.iter().filter(|r| r.span.is_none());
        timed.chain(facts).take(6).for_each(row);
    } else {
        report.rows.iter().take(6).for_each(row);
    }
}

fn illustration(visual: &mut Visual, card: &mut Summary) -> Option<ImageThumbnail> {
    match visual {
        Visual::Arrays(arrays) => {
            let plane = arrays.first.as_mut()?;
            if plane.width.min(plane.height) > 1 && plane.limits.is_some() {
                return raster::fitted(
                    ImageThumbnail {
                        width: plane.width as u32,
                        height: plane.height as u32,
                        premultiplied_rgba: std::mem::take(&mut plane.rgba),
                    },
                    true,
                );
            }
            card.bars = plane
                .values
                .iter()
                .map(|v| v.map_or(0., |x| plane.normalized(x)))
                .collect();
        }
        Visual::Asset(asset) => match &asset.kind {
            visual::Kind::Waves(waves) => {
                let wave = waves.first()?;
                card.bars = wave
                    .chunks(wave.len().div_ceil(160).max(1))
                    .map(|group| {
                        group.iter().copied().sum::<f32>() / group.len() as f32 * 0.5 + 0.5
                    })
                    .collect();
            }
            visual::Kind::Profile(profile) => {
                card.bars = profile.source.curves.iter().flatten().next()?.to_vec();
            }
            _ => {}
        },
        Visual::Blocks(blocks) => {
            let stage = blocks
                .stage
                .take()
                .or_else(|| blocks.costumes.iter_mut().find_map(|c| c.image.take()))?;
            return raster::fitted(stage, true);
        }
        Visual::Levels(levels) => {
            return raster::fitted(levels.textures.pop()?.image, true);
        }
        _ => {}
    }
    None
}
