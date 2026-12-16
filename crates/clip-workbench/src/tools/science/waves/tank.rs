//! Monochromatic point sources. Cache complex amplitudes independently
//! of the animation clock so that scrubbing does not repeat the wave sum.
use super::{accent, choices, field, format_unit, value};
use crate::tools::layout;
use egui::{Align2, Color32, FontId, Rect, Sense, Shape, TextureHandle, Ui, Vec2, pos2, vec2};
use std::f32::consts::TAU;

#[derive(Clone, Copy, PartialEq)]
struct Source {
    pos: Vec2,
    phase: f32,
}
#[derive(PartialEq)]
struct Field {
    sources: Vec<Source>,
    scale: f32,
    size: [usize; 2],
}
impl Field {
    fn sample(&self, at: Vec2, far: bool) -> Vec2 {
        let mut sum = Vec2::ZERO;
        for s in &self.sources {
            let travel = if far {
                -s.pos.dot(at)
            } else {
                (at - s.pos).length()
            };
            let weight = if far {
                1.
            } else {
                1. / travel.max(0.25).sqrt()
            };
            sum += Vec2::angled(s.phase + TAU * travel) * weight;
        }
        sum / self.sources.len() as f32
    }
    fn pixels(&self) -> Vec<Vec2> {
        let [w, h] = self.size;
        let center = vec2(w as f32, h as f32) * 0.5;
        (0..w * h)
            .map(|i| {
                self.sample(
                    (vec2((i % w) as f32, (i / w) as f32) + Vec2::splat(0.5) - center) * self.scale,
                    false,
                )
            })
            .collect()
    }
}
pub(super) struct Tank {
    free: Vec<Source>,
    idx: usize,
    mode: usize,
    n: usize,
    pitch: f64,
    angle: f64,
    span: f64,
    intensity: bool,
    run: bool,
    phase: f32,
    model: Option<Field>,
    samples: Vec<Vec2>,
    texture: Option<TextureHandle>,
    last: Option<(bool, f32)>,
}
impl Default for Tank {
    fn default() -> Self {
        Self {
            free: [-1., 1.]
                .map(|x| Source {
                    pos: vec2(x, 0.),
                    phase: 0.,
                })
                .to_vec(),
            idx: 0,
            mode: 0,
            n: 8,
            pitch: 0.5,
            angle: 20.,
            span: 12.,
            intensity: false,
            run: true,
            phase: 0.,
            model: None,
            samples: vec![],
            texture: None,
            last: None,
        }
    }
}
impl Tank {
    pub fn show(&mut self, ui: &mut Ui, lambda: f64) {
        let h = (ui.clip_rect().bottom() - ui.cursor().top() - 6.).max(430.);
        layout::split(
            ui,
            h,
            ui.available_width().mul_add(0.27, 0.).clamp(300., 390.),
            |left, right| {
                choices(left, &mut self.mode, &["Point sources", "Linear array"]);
                if self.mode == 0 {
                    self.source_ui(left)
                } else {
                    self.array_ui(left, lambda)
                }
                left.separator();
                let min = if self.mode == 1 {
                    (self.pitch * (self.n - 1) as f64 + 2.).max(4.)
                } else {
                    4.
                };
                self.span = self.span.max(min);
                field(left, "View width", &mut self.span, min..=70., "λ", 0.1);
                left.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.intensity, false, "Displacement");
                    ui.selectable_value(&mut self.intensity, true, "Intensity");
                    if !self.intensity {
                        ui.toggle_value(&mut self.run, "Animate");
                    }
                });
                self.canvas(right, h, lambda);
                left.separator();
                left.strong("Far field · normalized power");
                let side = (h - (left.cursor().top() - left.min_rect().top()) - 40.)
                    .clamp(160., left.available_width().max(160.));
                if let Some(model) = &self.model {
                    polar(left, model, side);
                }
            },
        );
    }
    fn source_ui(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for i in 0..self.free.len() {
                ui.selectable_value(&mut self.idx, i, (i + 1).to_string());
            }
            if ui
                .add_enabled(self.free.len() < 12, egui::Button::new("+"))
                .clicked()
            {
                self.idx = self.free.len();
                self.free.push(Source {
                    pos: vec2(0., self.idx as f32 * 0.24 - 1.5),
                    phase: 0.,
                });
            }
            if ui
                .add_enabled(self.free.len() > 1, egui::Button::new("Remove"))
                .clicked()
            {
                self.free.remove(self.idx);
                self.idx = self.idx.saturating_sub(1);
            }
        });
        let s = &mut self.free[self.idx];
        ui.horizontal_wrapped(|ui| {
            for (label, q) in [("x", &mut s.pos.x), ("y", &mut s.pos.y)] {
                ui.label(label);
                ui.add(
                    egui::DragValue::new(q)
                        .speed(0.01)
                        .range(-35.0..=35.)
                        .suffix(" λ"),
                );
            }
        });
        crate::tools::view::value_slider(ui, "−888°", &mut s.phase, 0., |v| {
            egui::Slider::new(v, -TAU / 2.0..=TAU / 2.)
                .custom_formatter(|p, _| format!("{:.0}°", p.to_degrees()))
                .custom_parser(|s| {
                    s.trim_end_matches('°')
                        .parse::<f64>()
                        .ok()
                        .map(f64::to_radians)
                })
                .text("Phase")
        });
        ui.weak("Drag a source to move it. Coordinates increase right and down.");
    }
    fn array_ui(&mut self, ui: &mut Ui, lambda: f64) {
        crate::tools::view::value_slider(ui, "88", &mut self.n, 8, |v| {
            egui::Slider::new(v, 2..=24).text("Elements")
        });
        field(ui, "Pitch", &mut self.pitch, 0.05..=2.5, "λ", 0.01);
        crate::tools::view::value_slider(ui, "−88.8°", &mut self.angle, 20., |v| {
            egui::Slider::new(v, -90.0..=90.).suffix("°").text("Steer")
        });
        value(ui, "Spacing", format_unit(self.pitch * lambda, "m"));
        value(
            ui,
            "Phase step",
            format!("{:.1}°", 360. * self.pitch * self.angle.to_radians().sin()),
        );
        if self.pitch * (1. + self.angle.to_radians().sin().abs()) >= 1. {
            ui.colored_label(ui.visuals().warn_fg_color, "Grating lobe in visible range");
        }
    }
    fn sources(&self) -> Vec<Source> {
        if self.mode == 0 {
            return self.free.clone();
        }
        (0..self.n)
            .map(|i| {
                let x = (i as f64 - (self.n - 1) as f64 / 2.) * self.pitch;
                Source {
                    pos: vec2(x as f32, 0.),
                    phase: TAU * (x * self.angle.to_radians().sin()) as f32,
                }
            })
            .collect()
    }
    fn drag_source(&mut self, response: &egui::Response, r: Rect, scale: f32) {
        if self.mode == 0
            && let Some(p) = response.interact_pointer_pos()
        {
            if response.drag_started() || response.clicked() {
                let origin = response
                    .ctx
                    .input(|i| i.pointer.press_origin())
                    .unwrap_or(p);
                self.idx = self
                    .free
                    .iter()
                    .enumerate()
                    .min_by(|(_, a), (_, b)| {
                        let d = |s: &Source| (r.center() + s.pos * scale - origin).length_sq();
                        d(a).total_cmp(&d(b))
                    })
                    .map_or(0, |(i, _)| i);
            }
            if response.dragged() {
                self.free[self.idx].pos = (r.clamp(p) - r.center()) / scale;
            }
        }
    }
    fn canvas(&mut self, ui: &mut Ui, h: f32, lambda: f64) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Reset tank").clicked() {
                *self = Self::default();
            }
            ui.weak("Width");
            ui.strong(format_unit(self.span * lambda, "m"));
            if !self.intensity && !self.run {
                crate::tools::view::value_slider(ui, "", &mut self.phase, 0., |v| {
                    egui::Slider::new(v, 0.0..=TAU)
                        .show_value(false)
                        .text("Time")
                });
            }
        });
        let (r, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), (h - 47.).max(260.)),
            Sense::click_and_drag(),
        );
        let span = self.span as f32;
        let scale = r.width() / span;
        self.drag_source(&response, r, scale);
        // While dragging a large array, bound the number of source-distance
        // evaluations per frame. Return to full resolution at pointer release.
        let sources = self.sources();
        let budget = if ui.input(|i| i.pointer.any_down()) {
            240_000.
        } else {
            4_000_000.
        };
        let aspect = r.height() / r.width().max(1.);
        let cap = (budget / sources.len() as f32 / aspect).sqrt();
        let w = r.width().min(cap).min(580. / aspect).clamp(48., 420.) as usize;
        let height = (w as f32 * aspect).round().clamp(40., 580.) as usize;
        let model = Field {
            sources,
            scale: span / w as f32,
            size: [w, height],
        };
        self.update(ui, &model);
        let paint = ui.painter_at(r);
        if let Some(tex) = &self.texture {
            paint.image(
                tex.id(),
                r,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        }
        for (i, s) in model.sources.iter().enumerate() {
            let center = r.center() + s.pos * scale;
            let selected = self.mode == 0 && self.idx == i;
            paint.circle(
                center,
                if self.mode == 0 { 10. } else { 4. },
                if selected { accent(ui) } else { Color32::WHITE },
                (1.5, Color32::BLACK),
            );
            if self.mode == 0 {
                paint.text(
                    center,
                    Align2::CENTER_CENTER,
                    i + 1,
                    FontId::monospace(12.),
                    Color32::BLACK,
                );
            }
        }
        if let Some(p) = response.hover_pos() {
            let a = model.sample((p - r.center()) / scale, false);
            response.on_hover_text(format!(
                "Amplitude {:.3} · phase {:.1}°",
                a.length(),
                a.angle().to_degrees()
            ));
        }
        self.model = Some(model);
    }
    fn update(&mut self, ui: &Ui, model: &Field) {
        if self.model.as_ref() != Some(model) {
            self.samples = model.pixels();
            self.last = None;
        }
        if self.run && !self.intensity {
            self.phase = (self.phase + ui.input(|i| i.stable_dt.min(0.06)) * 2.5) % TAU;
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(30));
        }
        let key = Some((self.intensity, self.phase));
        if self.last == key {
            return;
        }
        self.last = key;
        let dir = Vec2::angled(self.phase);
        let pixels = self
            .samples
            .iter()
            .map(|a| {
                let v = if self.intensity {
                    a.length_sq() * 1.8
                } else {
                    a.dot(dir)
                };
                let tint = if v > 0. {
                    Color32::from_rgb(61, 207, 228)
                } else {
                    Color32::from_rgb(255, 147, 73)
                };
                Color32::from_gray(28).lerp_to_gamma(tint, (v.abs() * 1.5).min(1.))
            })
            .collect();
        let image = egui::ColorImage::new(model.size, pixels);
        if let Some(tex) = &mut self.texture {
            tex.set(image, egui::TextureOptions::LINEAR)
        } else {
            self.texture = Some(ui.ctx().load_texture(
                "Ripple",
                image,
                egui::TextureOptions::LINEAR,
            ));
        }
    }
}
fn polar(ui: &mut Ui, field: &Field, side: f32) {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), side), Sense::hover());
    let p = ui.painter_at(r);
    let c = r.center();
    let radius = side * 0.43;
    let stroke = (1., ui.visuals().weak_text_color().gamma_multiply(0.5));
    for v in [0.25, 0.5, 0.75, 1.] {
        p.circle_stroke(c, radius * v, stroke);
    }
    for i in 0..8 {
        p.line_segment([c, c + Vec2::angled(TAU * i as f32 / 8.) * radius], stroke);
    }
    let samples: Vec<_> = (0..=720)
        .map(|i| {
            let dir = Vec2::angled(i as f32 * TAU / 720.);
            (dir, field.sample(dir, true).length_sq())
        })
        .collect();
    let max = samples.iter().map(|(_, a)| *a).fold(1e-9, f32::max);
    let line = samples
        .into_iter()
        .map(|(dir, a)| c + dir * (a / max * radius))
        .collect();
    p.add(Shape::line(line, (2., accent(ui))));
    p.text(
        r.center_top(),
        Align2::CENTER_TOP,
        "0°",
        FontId::proportional(11.),
        ui.visuals().text_color(),
    );
    if let Some(pos) = response.hover_pos() {
        let dir = (pos - c).normalized();
        let v = field.sample(dir, true).length_sq() / max;
        response.on_hover_text(format!(
            "{:.1}° · {:.1} dB",
            dir.x.atan2(-dir.y).to_degrees(),
            10. * v.max(1e-9).log10()
        ));
    }
}
#[test]
fn progressive_phase_steers_main_lobe() {
    let t = Tank {
        mode: 1,
        angle: 30.,
        ..Default::default()
    };
    let f = Field {
        sources: t.sources(),
        scale: 1.,
        size: [1, 1],
    };
    assert!((f.sample(vec2(0.5, -0.866), true).length() - 1.).abs() < 1e-5);
    assert!(f.sample(-Vec2::Y, true).length() < 1e-5);
}
