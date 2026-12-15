//! One render in flight. While orbiting, show each completed frame and
//! coalesce pointer events into the next one. Refine when motion ends.
use super::{
    geometry::Geometry,
    render::{self, Camera, Finish},
    view,
};
use crate::BackgroundJobs;
use egui::{Color32, Rect, Sense, TextureHandle, Ui, pos2, vec2};
use little_clip_core::jobs::task::Task;
use std::time::Duration;

#[derive(PartialEq, Clone)]
struct Request {
    body: Geometry,
    camera: Camera,
    finish: Finish,
    size: [usize; 2],
}
type Drawing = Result<TextureHandle, String>;

#[derive(Default)]
pub(super) struct Preview {
    camera: Camera,
    finish: Finish,
    pending: Option<(Request, Task<Drawing>)>,
    ready: Option<(Request, Drawing)>,
}
impl Preview {
    pub fn cutaway(&mut self) {
        if !self.camera.open {
            self.camera.reset(true);
        }
    }
    fn controls(&mut self, ui: &mut Ui) {
        let c = &mut self.camera;
        ui.horizontal_wrapped(|ui| {
            for (open, label) in [(false, "Exterior"), (true, "Cutaway")] {
                if ui.selectable_label(open == c.open, label).clicked() {
                    c.reset(open);
                }
            }
            ui.spacing_mut().slider_width = (ui.available_width() - 280.).clamp(74., 170.);
            ui.add(
                egui::Slider::new(&mut c.explode, 0.0..=1.0)
                    .show_value(false)
                    .text("Explode"),
            )
            .on_hover_text("Separate the six panels and remove the woofers");
            egui::ComboBox::from_id_salt("surface")
                .width(97.)
                .selected_text(format!("{:?}", self.finish))
                .show_ui(ui, |ui| {
                    for finish in [Finish::Walnut, Finish::Birch, Finish::Graphite] {
                        ui.selectable_value(&mut self.finish, finish, format!("{finish:?}"));
                    }
                });
            if ui
                .button("Fit")
                .on_hover_text("Reset the 3D view")
                .clicked()
            {
                c.reset(c.open);
            }
        });
    }

    fn texture(&mut self, ui: &Ui, request: Request) -> Option<&Drawing> {
        if let Some((key, task)) = &self.pending
            && let Some(result) = task.poll()
        {
            self.ready = Some((key.clone(), result.unwrap_or_else(|e| Err(e.to_string()))));
            self.pending = None;
        }
        if self.pending.is_none() && self.ready.as_ref().is_none_or(|(k, _)| *k != request) {
            let ctx = ui.ctx().clone();
            let key = request.clone();
            let task = Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
                let image = render::render(&key.body, key.camera, key.finish, key.size, cancel)?;
                let handle =
                    ctx.load_texture("Speaker cabinet", image, egui::TextureOptions::LINEAR);
                ctx.request_repaint();
                Ok(handle)
            });
            self.pending = Some((request, task));
        }
        if self.pending.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(12));
        }
        self.ready.as_ref().map(|(_, value)| value)
    }
    pub fn show(&mut self, ui: &mut Ui, body: &Geometry, height: f32) {
        let top = ui.cursor().top();
        self.controls(ui);
        let h = (height - (ui.cursor().top() - top)).max(170.);
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
        let c = &mut self.camera;
        let wheel = if response.hovered() {
            ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y))
        } else {
            0.
        };
        let delta = response.drag_delta();
        if response.dragged() && ui.input(|i| i.modifiers.shift) {
            c.pan[0] = (c.pan[0] + delta.x / rect.width()).clamp(-1.5, 1.5);
            c.pan[1] = (c.pan[1] + delta.y / h).clamp(-1.5, 1.5);
        } else if response.dragged() {
            c.yaw = (c.yaw - delta.x * 0.011).rem_euclid(std::f32::consts::TAU);
            c.tilt = (c.tilt + delta.y * 0.011).clamp(-1.54, 1.54);
        }
        if let Some(hover) = response.hover_pos()
            && wheel != 0.
        {
            let old = c.zoom;
            c.zoom = (c.zoom * (wheel / 320.).exp()).clamp(0.45, 5.);
            let anchor = (hover - rect.center()) / rect.size();
            let pan = anchor + (egui::Vec2::from(c.pan) - anchor) * (c.zoom / old);
            c.pan = pan
                .clamp(egui::Vec2::splat(-1.5), egui::Vec2::splat(1.5))
                .into();
        }
        if response.double_clicked() {
            c.reset(c.open);
        }
        let busy = response.dragged() || wheel != 0. || ui.input(|i| i.pointer.any_down());
        response
            .on_hover_cursor(if busy {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            })
            .on_hover_text(
                "Drag to orbit · Shift-drag to pan · Scroll to zoom · Double-click to fit",
            );
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 6., view::plot_bg(ui));
        let size = resolution(rect, ui.ctx().pixels_per_point(), busy);
        let request = Request {
            body: body.clone(),
            camera: self.camera,
            finish: self.finish,
            size,
        };
        match self.texture(ui, request) {
            Some(Ok(tex)) => {
                p.image(
                    tex.id(),
                    rect,
                    Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                    Color32::WHITE,
                );
            }
            Some(Err(message)) => {
                p.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    message,
                    egui::FontId::proportional(14.),
                    ui.visuals().error_fg_color,
                );
            }
            None => {
                egui::Spinner::new()
                    .paint_at(ui, Rect::from_center_size(rect.center(), vec2(24., 24.)));
            }
        }
    }
}
fn resolution(rect: Rect, ppp: f32, busy: bool) -> [usize; 2] {
    let budget: f32 = if busy { 160_000. } else { 2_800_000. };
    let factor = if busy { 1. } else { 2. };
    let scale = (factor * ppp)
        .min((budget / rect.area().max(1.)).sqrt())
        .min(4096. / rect.size().max_elem());
    [rect.width(), rect.height()].map(|v| (v * scale).round().max(2.) as usize)
}
