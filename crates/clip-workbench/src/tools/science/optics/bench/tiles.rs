//! Upload only the visible portion of full-size optical images at 1:1 zoom.
use crate::BackgroundJobs;
use egui::{TextureHandle, pos2, vec2};
use little_clip_core::jobs::task::{AsyncSlot, Task};
use std::time::Duration;

const TILE: u32 = 512;
#[derive(Default)]
pub(super) struct Tiles {
    tiles: Vec<([u32; 2], TextureHandle)>,
    pending: Option<AsyncSlot<[u32; 2], TextureHandle>>,
}

fn visible_tiles(area: egui::Rect, clip: egui::Rect, [w, h]: [u32; 2]) -> Vec<[u32; 2]> {
    let res = vec2(w as f32, h as f32);
    let visible = area.intersect(clip);
    if !visible.is_positive() {
        return vec![];
    }
    let start = (visible.min - area.min) / area.size() * res;
    let end = (visible.max - area.min) / area.size() * res;
    let mut result = vec![];
    for y in start.y as u32 / TILE..(end.y.ceil() as u32).min(h).div_ceil(TILE) {
        for x in start.x as u32 / TILE..(end.x.ceil() as u32).min(w).div_ceil(TILE) {
            result.push([x * TILE, y * TILE]);
        }
    }
    result
}

impl Tiles {
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn hide(&mut self) {
        self.pending = None;
    }

    pub fn draw(
        &mut self,
        p: &egui::Painter,
        size: [u32; 2],
        area: egui::Rect,
        tile: impl FnOnce([u32; 2], [u32; 2]) -> image::RgbaImage + Send + 'static,
    ) {
        let visible = visible_tiles(area, p.clip_rect(), size);
        if visible.len() > 96 {
            return;
        }
        if let Some((position, Ok(tex))) = AsyncSlot::take_ready(&mut self.pending) {
            self.tiles.push((position, tex));
        }
        self.tiles.retain(|(at, _)| visible.contains(at));
        let pixels = vec2(size[0] as f32, size[1] as f32);
        for (at, tex) in &self.tiles {
            let min = area.min + area.size() * vec2(at[0] as f32, at[1] as f32) / pixels;
            let rect = egui::Rect::from_min_size(min, area.size() * tex.size_vec2() / pixels);
            p.image(
                tex.id(),
                rect,
                egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                egui::Color32::WHITE,
            );
        }
        if self.pending.is_none()
            && let Some(at) = visible
                .into_iter()
                .find(|at| !self.tiles.iter().any(|tile| tile.0 == *at))
        {
            let ctx = p.ctx().clone();
            self.pending = Some(AsyncSlot::new(
                at,
                Task::start_unbounded(BackgroundJobs::global(), move |_| {
                    let extent = std::array::from_fn(|i| (size[i] - at[i]).min(TILE));
                    let pixels = tile(at, extent);
                    let texture = ctx.load_texture(
                        "Optical detail",
                        egui::ColorImage::from_rgba_unmultiplied(
                            extent.map(|v| v as usize),
                            &pixels,
                        ),
                        egui::TextureOptions::NEAREST,
                    );
                    ctx.request_repaint();
                    texture
                }),
            ));
        }
        if self.pending.is_some() {
            p.ctx().request_repaint_after(Duration::from_millis(24));
        }
    }
}

#[test]
fn zoom_fetches_only_tiles_intersecting_the_native_crop() {
    let area = egui::Rect::from_min_size(pos2(-1024., -512.), vec2(8000., 6000.));
    let clip = egui::Rect::from_min_size(pos2(0., 0.), vec2(512., 256.));
    assert_eq!(visible_tiles(area, clip, [8000, 6000]), vec![[1024, 512]]);
    let area = egui::Rect::from_min_size(pos2(-7992., -5990.), vec2(8000., 6000.));
    assert_eq!(visible_tiles(area, clip, [8000, 6000]), vec![[7680, 5632]]);
}
