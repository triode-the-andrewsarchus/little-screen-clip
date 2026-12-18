//! Coalesce analyzer motion on the bounded preview, without regenerating
//! the native map or touching its radiometric values on the UI thread.
use super::*;
use egui::{TextureHandle, TextureId, Vec2};
use little_clip_core::jobs::task::AsyncSlot;

type Key = (View, f32);
#[derive(Default)]
pub(in super::super) struct Preview {
    visible: Option<(Key, TextureHandle)>,
    pending: Option<AsyncSlot<Key, TextureHandle>>,
    high: Detail,
}

impl Preview {
    pub fn status(&self) -> Option<String> {
        if self.high.pending.is_some() && self.pending.is_none() {
            return Some("Loading native pixels…".into());
        }
        let job = self.pending.as_ref()?;
        if let Some(((View::Analyzer, angle), _)) = &self.visible
            && job.key.0 == View::Analyzer
        {
            return Some(format!("Showing {angle:.1}°…"));
        }
        Some("Updating preview…".into())
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        r: &ResultImage,
        view: View,
        angle: f32,
    ) -> (TextureId, Vec2) {
        let key = (view, if view == View::Analyzer { angle } else { 0. });
        if let Some((done, Ok(texture))) = AsyncSlot::take_ready(&mut self.pending)
            && done.0 == view
        {
            self.visible = Some((done, texture));
        }
        if view == View::Total {
            self.pending = None;
            return (r.texture.id(), r.texture.size_vec2());
        }
        if self.visible.as_ref().is_none_or(|(v, _)| *v != key) {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
            if self.pending.is_none() {
                let map = r.preview.clone();
                let ctx = ui.ctx().clone();
                self.pending = Some(AsyncSlot::new(
                    key,
                    Task::start_unbounded(BackgroundJobs::global(), move |_| {
                        let t = input::texture(&ctx, &map.image(view, angle));
                        ctx.request_repaint();
                        t
                    }),
                ));
            }
        }
        let texture = self
            .visible
            .as_ref()
            .filter(|v| v.0.0 == view)
            .map_or(&r.texture, |v| &v.1);
        (texture.id(), texture.size_vec2())
    }
}

const TILE: u32 = 512;
#[derive(Default)]
struct Detail {
    layer: Option<Key>,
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

impl Preview {
    pub fn detail(
        &mut self,
        p: &egui::Painter,
        r: &ResultImage,
        (view, angle): Key,
        area: egui::Rect,
    ) {
        let map = &r.map;
        let key = (view, if view == View::Analyzer { angle } else { 0. });
        let size = vec2(map.size[0] as f32, map.size[1] as f32);
        let magnification = (area.size() / size).min_elem() * p.ctx().pixels_per_point();
        if self.high.layer != Some(key) {
            self.high = Detail {
                layer: Some(key),
                ..Default::default()
            };
        }
        if map.size == r.preview.size || magnification < 0.65 || self.pending.is_some() {
            self.high.pending = None;
            return;
        }
        let visible = visible_tiles(area, p.clip_rect(), map.size);
        if visible.len() > 96 {
            return;
        }
        if let Some((position, Ok(tex))) = AsyncSlot::take_ready(&mut self.high.pending) {
            self.high.tiles.push((position, tex));
        }
        self.high.tiles.retain(|(at, _)| visible.contains(at));
        for (at, tex) in &self.high.tiles {
            let min = area.min + area.size() * vec2(at[0] as f32, at[1] as f32) / size;
            let rect = egui::Rect::from_min_size(min, area.size() * tex.size_vec2() / size);
            p.image(
                tex.id(),
                rect,
                egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                egui::Color32::WHITE,
            );
        }
        if self.high.pending.is_none()
            && let Some(at) = visible
                .into_iter()
                .find(|at| !self.high.tiles.iter().any(|tile| tile.0 == *at))
        {
            let map = map.clone();
            let ctx = p.ctx().clone();
            self.high.pending = Some(AsyncSlot::new(
                at,
                Task::start_unbounded(BackgroundJobs::global(), move |_| {
                    let extent = std::array::from_fn(|i| (map.size[i] - at[i]).min(TILE));
                    let pixels = map.tile(view, angle, at, extent);
                    let texture = ctx.load_texture(
                        "Native polarimetry",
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
        if self.high.pending.is_some() {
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
