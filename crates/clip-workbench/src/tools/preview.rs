//! Only the selected character needs a display-resolution texture.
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
        let size = texture.size_vec2();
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

fn render(index: usize, side: u32) -> Option<ColorImage> {
    let data = include_bytes!("../../assets/glyphs/previews.bin");
    let offset =
        |page: usize| Some(u32::from_le_bytes(*data.get(page * 4..)?.first_chunk()?) as usize);
    let page = index / 256;
    let bytes = zstd::stream::decode_all(data.get(offset(page)?..offset(page + 1)?)?).ok()?;
    let mut records = bytes.as_slice();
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
fn inspector_renders_curves_at_display_resolution_and_preserves_bitmap_strikes() {
    let catalog = super::index::load();
    let preview = |ch, side| {
        let index = catalog.binary_search_by_key(&ch, |g| g.ch).unwrap();
        render(index, side).unwrap()
    };
    for ch in ['⬅', 'ᣮ', '中', 'é'] {
        let image = preview(ch, 186);
        assert_eq!(image.size, [186, 186]);
        assert!(image.pixels.iter().any(|p| p.a() == 255));
        assert!(image.pixels.iter().any(|p| (1..255).contains(&p.a())));
    }
    let arrow = preview('⬅', 248);
    assert_eq!(arrow.size, [248, 248]);
    assert_eq!(arrow[(40, 124)].a(), 255);
    assert_eq!(arrow[(40, 65)].a(), 0);
    assert_eq!(arrow[(200, 124)].a(), 255);
    assert!(preview('🦄', 248).width() > 32);
}
