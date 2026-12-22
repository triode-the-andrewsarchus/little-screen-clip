//! The point in the image chooses a space–angle slice. Dragging along
//! one feature in that slice sets both the transverse point and depth.
use super::*;
use egui::{Color32, ColorImage, Rect, Sense, Stroke, TextureHandle, TextureOptions, pos2, vec2};

const GOLD: Color32 = Color32::from_rgb(255, 200, 99);
const ALL: Rect = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));

pub(super) struct Inspection {
    pub point: [f64; 2],
    pub vertical: bool,
    fit: f32,
    #[cfg(test)]
    pub(super) area: Option<Rect>,
    slice: Option<((u64, bool, usize), TextureHandle)>,
    error: Option<&'static str>,
}
impl Default for Inspection {
    fn default() -> Self {
        Self {
            point: [0.23, 0.33],
            vertical: false,
            fit: 1.,
            #[cfg(test)]
            area: None,
            slice: None,
            error: None,
        }
    }
}

impl Lab {
    pub(super) fn viewer(&mut self, ui: &mut Ui) {
        if self.tab == Tab::Setup {
            self.overview(ui);
            return;
        }
        if let Err(e) = self.views.complete.clone() {
            ui.vertical_centered(|ui| {
                ui.add_space(0.25 * ui.available_height());
                ui.heading("Angular views");
                ui.label(e);
                if ui.button("Choose views").clicked() {
                    self.tab = Tab::Setup;
                }
                if ui.button("Try the two-depth target").clicked() {
                    self.open_demo();
                }
            });
            return;
        }
        let Some(product) = &mut self.pipeline.shown else {
            ui.spinner();
            ui.label("Computing the first focus plane…");
            return;
        };
        ui.horizontal_wrapped(|ui| {
            let choices = [
                (View::Total, "Intensity"),
                (View::Analyzer, "Analyzer"),
                (View::Degree, "DoP"),
                (View::Angle, "Orientation"),
                (View::Circular, "Circular"),
            ];
            let name = choices
                .iter()
                .find(|(v, _)| *v == self.view)
                .map_or("View", |(_, name)| *name);
            let mut choose = |ui: &mut Ui| {
                for (view, label) in choices {
                    ui.selectable_value(&mut self.view, view, label);
                }
            };
            if ui.available_width() < 490. {
                egui::ComboBox::from_id_salt("focus-display")
                    .selected_text(name)
                    .width(115.)
                    .show_ui(ui, choose);
            } else {
                choose(ui);
            }
            preview::zoom_controls(ui, "Fit", &mut self.viewport, self.canvas.fit);
        });
        if self.view == View::Analyzer {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::Slider::new(&mut self.angle, 0.0..=180.)
                        .suffix("°")
                        .text("Analyzer"),
                );
                for angle in [0., 45., 90.] {
                    if ui.small_button(format!("{angle}°")).clicked() {
                        self.angle = angle;
                    }
                }
            });
        }
        let plot = (ui.available_height() * 0.23).clamp(54., 145.);
        let height = (ui.available_height() - plot - 84.).max(65.);
        self.canvas.picture(
            ui,
            product,
            &mut self.viewport,
            height,
            self.view,
            self.angle,
        );
        self.canvas.parallax(
            ui,
            &product.draft,
            self.views.revision,
            &mut self.focus,
            plot,
        );
    }
}

impl Inspection {
    fn picture(
        &mut self,
        ui: &mut Ui,
        p: &mut render::Product,
        viewport: &mut Viewport,
        height: f32,
        view: View,
        angle: f32,
    ) {
        let result = &p.plane;
        let [w, h] = result.map.size;
        let size = vec2(w as f32, h as f32);
        let (id, _) = p.analyzer.show(ui, result, view, angle);
        let (area, hit) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let paint = ui.painter_at(area);
        paint.rect_filled(area, 6., view::plot_bg(ui));
        let image = viewport.edit(ui, area, &hit, size);
        self.fit = (area.size() / size).min_elem();
        paint.image(id, image, ALL, Color32::WHITE);
        p.analyzer.detail(&paint, result, (view, angle), image);
        if (hit.clicked() || hit.dragged_by(egui::PointerButton::Primary))
            && let Some(pos) = hit.interact_pointer_pos().filter(|q| image.contains(*q))
        {
            let v = (pos - image.min) / image.size();
            self.point = [v.x.into(), v.y.into()];
            self.error = None;
        }
        let probe = image.min + image.size() * vec2(self.point[0] as f32, self.point[1] as f32);
        for (width, color) in [(3., Color32::BLACK), (1.3, GOLD)] {
            paint.circle_stroke(probe, 6., Stroke::new(width, color));
            for sign in [1., -1.] {
                for delta in [vec2(0., 1.), vec2(1., 0.)] {
                    paint.line_segment(
                        [probe + delta * sign * 8., probe + delta * sign * 13.],
                        Stroke::new(width, color),
                    );
                }
            }
        }
        let x = index(self.point[0], w);
        let y = index(self.point[1], h);
        let sample = result.map.pixels[x + y * w as usize];
        let [i, q, u, v] = sample.state(None);
        ui.horizontal_wrapped(|ui| {
            let full = format!("({x}, {y})   I {i:.4}  Q {q:+.4}  U {u:+.4}  V {v:+.4}");
            if ui.available_width() < 470. {
                ui.monospace(format!("I {i:.3}  Q {q:+.3}  U {u:+.3}  V {v:+.3}"))
                    .on_hover_text(full);
            } else {
                ui.monospace(full);
            }
            if let Some(msg) = p.analyzer.status() {
                ui.weak(msg);
            }
        });
        hit.on_hover_text(
            "Click or drag to choose a feature · Scroll to zoom · Middle-drag to pan",
        );
    }

    fn parallax(&mut self, ui: &mut Ui, field: &Stack, rev: u64, focus: &mut Focus, height: f32) {
        let a = field.array();
        if a.count.contains(&1) {
            self.vertical = a.count[0] == 1;
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong("Parallax");
            if !a.count.contains(&1) {
                ui.selectable_value(&mut self.vertical, false, "X");
                ui.selectable_value(&mut self.vertical, true, "Y");
            }
            if let Some(e) = self.error {
                ui.colored_label(ui.visuals().warn_fg_color, e);
            } else {
                ui.weak(if ui.clip_rect().width() > 500. {
                    "Drag along a feature across views to refocus."
                } else {
                    "Drag a feature to focus."
                });
            }
        });
        let (area, hit) = ui.allocate_exact_size(
            vec2(
                ui.available_width(),
                height.min(ui.available_height().max(24.)),
            ),
            Sense::click_and_drag(),
        );
        #[cfg(test)]
        {
            self.area = Some(area);
        }
        let plot = Plot::new(field, self.vertical);
        if let Some(origin) = ui.input(|i| i.pointer.press_origin())
            && hit.dragged()
            && let Some(p) = hit.interact_pointer_pos()
        {
            let delta = (p - origin) / area.size();
            if delta.y.abs() * plot.count as f32 > 0.55 {
                let start = (origin - area.min) / area.size();
                match plot.track(
                    [start.x.into(), start.y.into()],
                    [delta.x.into(), delta.y.into()],
                ) {
                    Some((z, u)) => {
                        self.error = None;
                        focus.z_mm = z;
                        self.point[plot.d] = u;
                    }
                    None => self.error = Some("No finite depth for this slope."),
                }
            }
        }
        let Ok(shear) = a.shear(focus.z_mm) else {
            return;
        };
        let row = a.count[1 - plot.d] / 2;
        let cross = a.position(if self.vertical { row } else { row * a.count[0] })[1 - plot.d];
        let cross_size = field.size()[1 - plot.d];
        let at =
            self.point[1 - plot.d] - shear * cross / (field.pitch_mm() * f64::from(cross_size));
        let slice = index(at, cross_size);
        let key = (rev, self.vertical, slice);
        if self.slice.as_ref().is_none_or(|s| s.0 != key)
            && let Ok(data) = field.slice(self.vertical, slice, row)
        {
            let sz = [field.size()[plot.d], plot.count as u32];
            let map = Map::new(
                sz,
                data.into_iter().map(render::pixel).collect(),
                clip_optics::archive::Origin::Generated,
            );
            let tex = ColorImage::from_rgba_unmultiplied(
                sz.map(|v| v as usize),
                &map.image(View::Total, 0.),
            );
            self.slice = Some((
                key,
                ui.ctx()
                    .load_texture("parallax", tex, TextureOptions::NEAREST),
            ));
        }
        let p = ui.painter_at(area);
        if let Some((_, tex)) = &self.slice {
            p.image(tex.id(), area, ALL, Color32::WHITE);
        }
        let endpoints = [0., 1.].map(|v| {
            let u = self.point[plot.d] - shear * plot.position(v) / plot.span;
            area.min + area.size() * vec2(u as f32, v as f32)
        });
        p.line_segment(endpoints, Stroke::new(3., Color32::BLACK));
        p.line_segment(endpoints, Stroke::new(1.4, GOLD));
        if hit.dragged()
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
            && let Some(pos) = hit.interact_pointer_pos()
        {
            p.line_segment(
                [area.clamp(origin), area.clamp(pos)],
                Stroke::new(2., Color32::from_rgb(100, 220, 255)),
            );
            let badge_pos = area.right_top() + vec2(-6., 6.);
            let text = format!("z = {:+.2} mm", focus.z_mm);
            let bg = Rect::from_min_size(badge_pos - vec2(96., 0.), vec2(96., 20.));
            p.rect_filled(bg, 4., Color32::from_black_alpha(185));
            p.text(
                bg.center(),
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::monospace(11.),
                Color32::WHITE,
            );
        }
        hit.on_hover_text("Each row shows a different camera’s intensity along the same line. The gold track predicts where the selected point falls in each view.");
    }
}

fn index(u: f64, n: u32) -> usize {
    ((u * n as f64) as usize).min(n as usize - 1)
}

struct Plot {
    array: Array,
    d: usize,
    count: usize,
    span: f64,
}

impl Plot {
    fn new(field: &Stack, vertical: bool) -> Self {
        let d = usize::from(vertical);
        let array = field.array();
        Self {
            d,
            array,
            count: array.count[d],
            span: field.pitch_mm() * f64::from(field.size()[d]),
        }
    }

    fn position(&self, v: f64) -> f64 {
        self.array.center[self.d] + self.array.step[self.d] * (v - 0.5) * self.count as f64
    }

    fn track(&self, [x, y]: [f64; 2], [dx, dy]: [f64; 2]) -> Option<(f64, f64)> {
        let slope = -dx * self.span / (dy * self.count as f64 * self.array.step[self.d]);
        let z = Projection::depth(self.array.plane, slope)?;
        let u = x + slope * self.position(y) / self.span;
        self.array.shear(z).ok()?;
        Some((z, u.clamp(0., 1.)))
    }
}
