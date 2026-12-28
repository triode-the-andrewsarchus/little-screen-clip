//! Rasterize selected and enlarged glyphs from the same paged outlines.
use egui::{Color32, ColorImage, Rect, TextureHandle, Ui};
use little_clip_core::{BackgroundJobs, JobError, jobs::task::Task};
use std::time::Duration;
use tiny_skia::{FillRule, Mask, PathBuilder, Transform};

#[derive(Default)]
pub(super) struct Preview {
    key: Option<(usize, u32)>,
    task: Option<Task<Option<ColorImage>>>,
    texture: Option<TextureHandle>,
}

impl Preview {
    pub fn show(&mut self, ui: &Ui, index: usize, rect: Rect, ink: Color32) -> bool {
        let side = (rect.width() * ui.ctx().pixels_per_point())
            .ceil()
            .clamp(4., 1024.) as u32;
        if self.key != Some((index, side)) {
            self.key = Some((index, side));
            self.texture = None;
            self.task = Some(Task::start_unbounded(BackgroundJobs::global(), move |_| {
                render(index, side)
            }));
        }
        if let Some(result) = self.task.as_ref().and_then(Task::poll) {
            self.task = None;
            match result {
                Ok(Some(image)) => {
                    self.texture = Some(ui.ctx().load_texture(
                        "selected-glyph",
                        image,
                        egui::TextureOptions::LINEAR,
                    ))
                }
                Err(JobError::QueueFull) => self.key = None,
                _ => return false,
            }
        }
        if self.task.is_some() || self.key.is_none() {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
        let Some(texture) = &self.texture else {
            return false;
        };
        let size = texture.resolution_vec2();
        let target = Rect::from_center_size(rect.center(), size * (rect.width() / size.max_elem()));
        ui.painter().image(
            texture.id(),
            target,
            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
            ink,
        );
        true
    }
}

/// One bounded refinement pass per map and scale. Group requests by source
/// page so even densely related characters share their decompression.
#[derive(Default)]
pub(super) struct MapPreviews {
    scale: Option<f32>,
    task: Option<Task<Vec<(char, ColorImage)>>>,
}

impl MapPreviews {
    pub fn update(
        &mut self,
        ctx: &egui::Context,
        scale: f32,
        data: &super::Matches,
        cache: &mut std::collections::HashMap<char, TextureHandle>,
    ) {
        // Bound atlas memory even on very large or high-density displays.
        let scale = (scale * ctx.pixels_per_point()).min(5.);
        if self.scale != Some(scale) {
            self.scale = Some(scale);
            let mut requests = Vec::new();
            for (&index, slot) in data.indices.iter().zip(super::map::TILES.iter()) {
                let ch = data.catalog[index].ch;
                let side = (slot.size().min_elem() * scale * super::GLYPH_FRACTION).ceil() as u32;
                let existing = cache
                    .get(&ch)
                    .map_or(super::index::SIDE, |t| t.resolution()[0]);
                if side as usize > existing {
                    requests.push((index, ch, side));
                }
            }
            self.task = (!requests.is_empty()).then(|| {
                Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
                    render_batch(requests, cancel)
                })
            });
        }
        if let Some(result) = self.task.as_ref().and_then(Task::poll) {
            self.task = None;
            match result {
                Ok(images) => {
                    for (ch, image) in images {
                        cache.insert(
                            ch,
                            ctx.load_texture(
                                format!("glyph-{:X}", ch as u32),
                                image,
                                egui::TextureOptions::LINEAR,
                            ),
                        );
                    }
                }
                Err(JobError::QueueFull) => self.scale = None,
                Err(_) => {}
            }
        }
        if self.task.is_some() || self.scale.is_none() {
            ctx.request_repaint_after(Duration::from_millis(25));
        }
    }
}

fn render_batch(
    mut requests: Vec<(usize, char, u32)>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Vec<(char, ColorImage)> {
    requests.sort_unstable();
    let mut images = Vec::with_capacity(requests.len());
    for group in requests.chunk_by(|a, b| a.0 / 256 == b.0 / 256) {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        let Some(page) = decode_page(group[0].0 / 256) else {
            continue;
        };
        for &(index, ch, side) in group {
            if let Some(image) = render_record(&page, index, side) {
                images.push((ch, image));
            }
        }
    }
    images
}

fn decode_page(page: usize) -> Option<Vec<u8>> {
    let data = include_bytes!("../../assets/glyphs/previews.bin");
    let offset =
        |page: usize| Some(u32::from_le_bytes(*data.get(page * 4..)?.first_chunk()?) as usize);
    zstd::stream::decode_all(data.get(offset(page)?..offset(page + 1)?)?).ok()
}

fn render(index: usize, side: u32) -> Option<ColorImage> {
    let bytes = decode_page(index / 256)?;
    render_record(&bytes, index, side)
}

fn render_record(mut records: &[u8], index: usize, side: u32) -> Option<ColorImage> {
    for i in 0..=index % 256 {
        let (length, tail) = records.split_first_chunk()?;
        let (glyph, rest) = tail.split_at_checked(u32::from_le_bytes(*length) as usize)?;
        if i == index % 256 {
            return rasterize(glyph, side);
        }
        records = rest;
    }
    None
}

fn rasterize(record: &[u8], side: u32) -> Option<ColorImage> {
    let (size, alpha) = if let [0, w1, w2, h1, h2, coverage @ ..] = record {
        let w = u16::from_le_bytes([*w1, *w2]) as usize;
        let h = u16::from_le_bytes([*h1, *h2]) as usize;
        if coverage.len() != w * h {
            return None;
        }
        ([w, h], coverage.to_vec())
    } else {
        let path = outline(record)?;
        let bounds = path.compute_tight_bounds()?;
        let half = side as f32 / 2.;
        let scale = (side as f32 - 2.) / bounds.width().max(bounds.height());
        let transform = Transform::from_row(
            scale,
            0.,
            0.,
            -scale,
            half - (bounds.left() + bounds.right()) * 0.5 * scale,
            half + (bounds.top() + bounds.bottom()) * 0.5 * scale,
        );
        let mut mask = Mask::new(side, side)?;
        mask.fill_path(&path, FillRule::Winding, true, transform);
        ([side as usize; 2], mask.take())
    };
    Some(ColorImage::new(
        size,
        alpha.into_iter().map(Color32::from_white_alpha).collect(),
    ))
}

fn outline(mut record: &[u8]) -> Option<tiny_skia::Path> {
    let mut builder = PathBuilder::new();
    while let Some((&op, rest)) = record.split_first() {
        // Move, line, quadratic, cubic and close take 1, 1, 2, 3 and 0 points.
        let count = *[2, 2, 4, 6, 0].get(op.checked_sub(1)? as usize)?;
        let (bytes, tail) = rest.split_at_checked(count * 2)?;
        record = tail;
        let mut coords = [0.; 6];
        for (dest, pair) in coords.iter_mut().zip(bytes.as_chunks::<2>().0) {
            *dest = f32::from(i16::from_le_bytes(*pair));
        }
        let [x, y, x1, y1, x2, y2] = coords;
        match op {
            1 => builder.move_to(x, y),
            2 => builder.line_to(x, y),
            3 => builder.quad_to(x, y, x1, y1),
            4 => builder.cubic_to(x, y, x1, y1, x2, y2),
            5 => builder.close(),
            _ => return None,
        }
    }
    builder.finish()
}

#[test]
fn inspector_renders_curves_and_monochrome_emoji_at_display_resolution() {
    let catalog = super::index::load();
    let preview = |ch, side| {
        let index = catalog.binary_search_by_key(&ch, |g| g.ch).unwrap();
        render(index, side).unwrap()
    };
    for ch in ['⬅', 'ᣮ', '中', 'é', '🥲', '🦄'] {
        let image = preview(ch, 186);
        assert_eq!(image.resolution(), [186, 186]);
        assert!(image.pixels().iter().any(|p| p.a() == 255));
        assert!(image.pixels().iter().any(|p| (1..255).contains(&p.a())));
    }
    let arrow = preview('⬅', 248);
    assert_eq!(arrow.resolution(), [248, 248]);
    assert_eq!(arrow[(40, 124)].a(), 255);
    assert_eq!(arrow[(40, 65)].a(), 0);
    assert_eq!(arrow[(200, 124)].a(), 255);
    assert_eq!(preview('🥲', 248)[(124, 124)].a(), 0);
}
