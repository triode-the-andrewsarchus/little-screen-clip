//! Coalesce analyzer motion on the bounded preview, without regenerating
//! the native map or touching its radiometric values on the UI thread.
use super::super::tiles::Tiles;
use super::*;
use egui::{TextureHandle, TextureId, Vec2};
use little_clip_core::jobs::task::AsyncSlot;

type Key = (View, f32);
#[derive(Default)]
pub(in super::super) struct Preview {
    visible: Option<(Key, TextureHandle)>,
    pending: Option<AsyncSlot<Key, TextureHandle>>,
    layer: Option<Key>,
    high: Tiles,
}

impl Preview {
    pub fn status(&self) -> Option<String> {
        if self.high.pending() && self.pending.is_none() {
            return Some("Loading native pixels…".into());
        }
        let job = self.pending.as_ref()?;
        if let Some(((view, angle), _)) = &self.visible
            && view.uses_angle()
            && job.key.0 == *view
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
        let key = (view, if view.uses_angle() { angle } else { 0. });
        if let Some((done, Ok(texture))) = AsyncSlot::take_ready(&mut self.pending)
            && done.0 == view
        {
            self.visible = Some((done, texture));
        }
        if view == View::Total {
            self.pending = None;
            return (r.texture.id(), r.texture.resolution_vec2());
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
        (texture.id(), texture.resolution_vec2())
    }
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
        let key = (view, if view.uses_angle() { angle } else { 0. });
        let size = vec2(map.size[0] as f32, map.size[1] as f32);
        let magnification = (area.size() / size).min_elem() * p.ctx().pixels_per_point();
        if self.layer != Some(key) {
            self.layer = Some(key);
            self.high = Tiles::default();
        }
        if map.size == r.preview.size || magnification < 0.65 || self.pending.is_some() {
            self.high.hide();
            return;
        }
        let map = map.clone();
        self.high.draw(p, map.size, area, move |at, extent| {
            map.tile(view, angle, at, extent)
        });
    }
}
