//! Punches are vector geometry. Only relight when the remaining metal,
//! profile or finish changes. A long paint stroke coalesces into the next
//! frame without restarting an in-flight texture on every cursor event.
use super::*;
use crate::BackgroundJobs;
use little_clip_core::jobs::task::{AsyncSlot, Task};

struct Light {
    sheet: Arc<Sheet>,
    alloy: usize,
    profile: Plate,
    pixels: usize,
}

impl Light {
    fn matches(&self, next: &Self) -> bool {
        self.pixels >= next.pixels
            && self.alloy == next.alloy
            && self.profile == next.profile
            && (Arc::ptr_eq(&self.sheet, &next.sheet)
                || (self.sheet.radius_mm == next.sheet.radius_mm
                    && self.sheet.outline == next.sheet.outline
                    && self.sheet.lathe == next.sheet.lathe
                    && self.sheet.marks == next.sheet.marks))
    }
}

#[derive(Default)]
pub(super) struct Shade {
    last: Option<(Light, egui::TextureHandle)>,
    job: Option<AsyncSlot<Light, Option<egui::ColorImage>>>,
}

impl Shade {
    pub fn stop(&mut self) {
        self.job = None;
    }

    pub fn texture(
        &mut self,
        ctx: &egui::Context,
        diameter: f32,
        sheet: &Arc<Sheet>,
        p: Piece,
    ) -> Option<egui::TextureId> {
        if let Some((key, Ok(Some(image)))) = AsyncSlot::take_ready(&mut self.job) {
            self.last = Some((
                key,
                ctx.load_texture("Work surface", image, egui::TextureOptions::LINEAR),
            ));
        }
        let pixels = if diameter * ctx.pixels_per_point() > 1140. {
            1664
        } else {
            1024
        };
        let next = Light {
            sheet: sheet.clone(),
            profile: p.plate,
            alloy: p.material,
            pixels,
        };
        if self.job.is_none() && !self.last.as_ref().is_some_and(|(k, _)| k.matches(&next)) {
            let plate = next.profile;
            let alloy = next.alloy;
            let data = sheet.clone();
            self.job = Some(AsyncSlot::new(
                next,
                Task::start_unbounded(BackgroundJobs::global(), move |stop| {
                    render(plate, alloy, &data, pixels, false, &|| {
                        stop.load(std::sync::atomic::Ordering::Relaxed)
                    })
                }),
            ));
        }
        if self.job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(32));
        }
        self.last
            .as_ref()
            .filter(|(k, _)| k.sheet.outline.sides == sheet.outline.sides)
            .map(|(_, t)| t.id())
    }
}
