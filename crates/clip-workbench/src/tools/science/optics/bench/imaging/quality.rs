use super::{
    super::{Kind, Project, V, view},
    plots::{AQUA, Chart, GOLD, metric, panels},
    spots::{Spot, measure},
};
use crate::BackgroundJobs;
use egui::{Align2, Color32, FontId, Rect, Sense, Ui, vec2};
use little_clip_core::jobs::task::Task;
use std::time::Duration;

#[derive(Default, PartialEq, Clone, Copy)]
enum Analysis {
    #[default]
    Geometric,
    Hybrid,
    Camera,
}

#[derive(Default)]
pub(in super::super) struct QualityPanel {
    key: Option<(Project, V)>,
    job: Option<Task<Option<Vec<Option<Spot>>>>>,
    spots: Vec<Option<Spot>>,
    direction: usize,
    analysis: Analysis,
    custom: Option<V>,
    pub picture: Option<super::hybrid::Picture>,
    pub plan: Option<super::probe::Plan>,
    hybrid: super::hybrid::Panel,
    index: usize,
    enlarged: Option<usize>,
    detail_tab: usize,
    field_tab: usize,
    psf: bool,
    transfer: Option<(usize, Vec<V>)>,
}
const STEPS: usize = 8;
impl QualityPanel {
    pub fn polarized(incident: super::super::light::Settings) -> Self {
        Self {
            analysis: Analysis::Hybrid,
            hybrid: super::hybrid::Panel::polarized(incident),
            ..Self::default()
        }
    }

    fn stop_spots(&mut self) {
        if self.job.take().is_some() {
            self.key = None;
        }
    }

    pub fn suspend(&mut self) {
        self.stop_spots();
        self.hybrid.suspend();
    }

    fn navigation(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let choices = [
                (Analysis::Geometric, "Geometric"),
                (Analysis::Hybrid, "Hybrid · wave PSF"),
                (Analysis::Camera, "Hybrid camera"),
            ];
            let current = choices[self.analysis as usize].1;
            let mut choose = |ui: &mut Ui| {
                for (mode, label) in choices {
                    ui.selectable_value(&mut self.analysis, mode, label);
                }
            };
            if ui.available_width() < 440. {
                egui::ComboBox::from_id_salt("quality-engine")
                    .width(172.)
                    .selected_text(current)
                    .show_ui(ui, choose);
            } else {
                choose(ui);
            }
            if self.analysis == Analysis::Camera {
                return;
            }
            ui.separator();
            ui.strong("Field");
            for (i, label) in ["Vertical", "Horizontal", "Diagonal"].iter().enumerate() {
                ui.selectable_value(&mut self.direction, i, *label);
            }
            if let Some(v) = self.custom {
                ui.selectable_value(&mut self.direction, 3, "Picked point")
                    .on_hover_text(format!("Object position ({:+.4}, {:+.4}) mm", v.x, v.y));
            }
        });
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        p: &mut Project,
        photo: Option<super::super::preview::Source<'_>>,
        h: f32,
        save: &mut crate::tools::art::ToolExport,
    ) {
        let Some(source) = super::super::Part::active_photo(&p.scene) else {
            self.suspend();
            ui.weak("Enable a photo source to measure field quality.");
            return;
        };
        let photo = photo.map(super::hybrid::Photo::from);
        self.navigation(ui);
        if self.analysis == Analysis::Camera {
            self.stop_spots();
            match self.hybrid.photograph(ui, p, photo, h, save) {
                Some(super::hybrid::Action::Inspect(point, _)) => {
                    self.custom = Some(point);
                    self.direction = 3;
                    self.analysis = Analysis::Hybrid;
                }
                Some(super::hybrid::Action::Study(plan)) => self.plan = Some(plan),
                Some(super::hybrid::Action::Transfer(image)) => self.picture = Some(image),
                None => {}
            }
            return;
        }
        let aspect = photo.as_ref().map_or(1., super::hybrid::Photo::aspect);
        let end = match self.direction {
            0 => V::new(0., 1.) * source.half,
            1 => V::new(aspect, 0.) * source.half,
            2 => V::new(aspect, 1.) * source.half,
            _ => self.custom.unwrap_or_default(),
        };
        if self.analysis == Analysis::Hybrid {
            self.stop_spots();
            self.hybrid.show(ui, p, end, h, photo, save);
            self.plan = self.hybrid.plan.take();
            return;
        }
        self.hybrid.suspend();
        let ready = self.refresh(ui, p, end);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.psf, false, "Spot diagram");
            ui.selectable_value(&mut self.psf, true, "Point spread");
            if self.job.is_some() {
                ui.separator();
                ui.spinner();
                ui.weak("Updating · previous measurements paused");
            } else {
                ui.weak("Click a field cell to inspect & enlarge");
            }
        });
        if !ready {
            return;
        }
        ui.add_enabled_ui(self.job.is_none(), |ui| self.geometric(ui, p, h));
    }

    fn spot_legend(ui: &mut Ui, p: &Project, radius: f64) {
        ui.horizontal_wrapped(|ui| {
            ui.weak(format!(
                "RMS radius · ±{:.2} µm · dashed = Airy disk",
                radius * 1000.
            ));
            if p.rgb {
                for (c, nm) in COLORS.into_iter().zip(super::super::plate::RGB) {
                    ui.colored_label(view::trace_color(ui, c), format!("{nm} nm"));
                }
            }
            ui.separator();
            ui.colored_label(view::trace_color(ui, AQUA), "Horizontal");
            ui.colored_label(view::trace_color(ui, GOLD), "Vertical");
        });
    }

    fn geometric(&mut self, ui: &mut Ui, p: &mut Project, h: f32) {
        self.index = self.index.min(self.spots.len().saturating_sub(1));
        let top = ui.cursor().top();
        if self.enlarged.is_some() && ui.available_width() >= 680. {
            ui.columns(2, |cols| {
                let (left, right) = cols.split_at_mut(1);
                let radius = self.spot_grid(&mut left[0], h);
                Self::spot_legend(&mut left[0], p, radius);
                self.enlargement(&mut right[0]);
            });
        } else {
            let radius = self.spot_grid(ui, h);
            Self::spot_legend(ui, p, radius);
            self.enlargement(ui);
        }
        let dh = (h - (ui.cursor().top() - top) - 140.).max(300.) / 2.;
        if let Some(s) = &self.spots[self.index] {
            let max = (1.5 / (s.fit.rms(0.) + 1e-6)).clamp(0.1, 200.);
            if self.transfer.as_ref().is_none_or(|(i, _)| *i != self.index) {
                self.transfer = Some((
                    self.index,
                    (0..=80)
                        .map(|i| s.contrast(max * i as f64 / 80.) * 100.)
                        .collect(),
                ));
            }
            let offset = details(
                ui,
                s,
                dh,
                max,
                &self.transfer.as_ref().unwrap().1,
                &mut self.detail_tab,
            );
            if let Some(z) = offset
                && let Some(i) = p.scene.iter().position(|v| v.kind == Kind::Plate)
            {
                let plate = &p.scene[i];
                p.move_component(i, plate.pos + plate.axis() * z);
            }
        } else {
            ui.weak("This field is blocked. Check the source cone, alignment and apertures.");
        }
        self.field_charts(ui, dh);
    }
    fn enlargement(&mut self, ui: &mut Ui) {
        let Some(enlarged_idx) = self.enlarged else {
            return;
        };
        let Some(Some(s)) = self.spots.get(enlarged_idx) else {
            self.enlarged = None;
            return;
        };
        let mut close = false;
        egui::Frame::new()
            .inner_margin(vec2(10., 8.))
            .corner_radius(6.)
            .fill(view::plot_bg(ui))
            .stroke((1., super::super::accent(ui).gamma_multiply(0.5)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(format!(
                        "Enlarged spot · {:.1}% field",
                        100. * enlarged_idx as f64 / STEPS as f64
                    ));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                    });
                });
                let layout = if ui.available_width() < 420. {
                    egui::Layout::top_down(egui::Align::Min)
                } else {
                    egui::Layout::left_to_right(egui::Align::Center)
                };
                ui.with_layout(layout, |ui| {
                    let spot_radius = (s.geo_radius_mm() * 1.15)
                        .max(s.airy_radius_mm() * 1.35)
                        .max(0.005);
                    let (big_r, _) = ui.allocate_exact_size(vec2(190., 190.), Sense::hover());
                    ui.painter()
                        .rect_filled(big_r, 4., ui.visuals().extreme_bg_color);
                    paint_spot(ui, s, big_r.shrink(8.), spot_radius, self.psf);
                    ui.vertical(|ui| {
                        ui.monospace(format!("Box ±{:.2} µm", spot_radius * 1000.));
                        ui.monospace(format!("RMS radius  {:.2} µm", s.fit.rms(0.) * 1000.));
                        ui.monospace(format!("GEO radius  {:.2} µm", s.geo_radius_mm() * 1000.));
                        ui.monospace(format!("Airy radius {:.2} µm", s.airy_radius_mm() * 1000.));
                        ui.monospace(format!("Throughput  {:.1}%", s.throughput * 100.));
                        ui.monospace(format!("Best focus  {:+.3} mm", s.fit.focus()));
                    });
                });
            });
        if close {
            self.enlarged = None;
        }
    }
    fn spot_grid(&mut self, ui: &mut Ui, h: f32) -> f64 {
        let row_h = (h * 0.21).clamp(100., 220.);
        let radius = self
            .spots
            .iter()
            .flatten()
            .map(|s| (s.fit.rms(0.) * 2.4).max(s.airy_radius_mm() * 1.25))
            .fold(0.005, f64::max);
        let gap = ui.spacing().item_spacing.x;
        let count = ((ui.available_width() + gap) / (90. + gap))
            .floor()
            .clamp(1., (STEPS + 1) as f32) as usize;
        let rows = (STEPS + 1).div_ceil(count);
        let columns = (STEPS + 1).div_ceil(rows);
        let width = ((ui.available_width() + gap) / columns as f32 - gap).max(1.);
        ui.horizontal_wrapped(|ui| {
            for (i, s) in self.spots.iter().enumerate() {
                let (r, response) = ui.allocate_exact_size(vec2(width, row_h), Sense::click());
                if response.clicked() {
                    if self.enlarged == Some(i) {
                        self.enlarged = None;
                    } else {
                        self.index = i;
                        self.enlarged = Some(i);
                    }
                }
                let painter = ui.painter_at(r);
                painter.rect_filled(r, 5., view::plot_bg(ui));
                if i == self.index || self.enlarged == Some(i) || response.hovered() {
                    painter.rect_stroke(
                        r,
                        5.,
                        (1.5, super::super::accent(ui)),
                        egui::StrokeKind::Inside,
                    );
                }
                let ink = ui.visuals().text_color();
                painter.text(
                    r.center_top() + vec2(0., 5.),
                    Align2::CENTER_TOP,
                    format!("{:.1}%", 100. * i as f64 / STEPS as f64),
                    FontId::proportional(13.),
                    ink,
                );
                let description = if let Some(s) = s {
                    let scale = (r.width() - 8.).min(r.height() - 48.).max(1.);
                    paint_spot(
                        ui,
                        s,
                        Rect::from_center_size(r.center(), vec2(scale, scale)),
                        radius,
                        self.psf,
                    );
                    format!("{:.2} µm", s.fit.rms(0.) * 1000.)
                } else {
                    "Blocked".into()
                };
                painter.text(
                    r.center_bottom() - vec2(0., 5.),
                    Align2::CENTER_BOTTOM,
                    description,
                    FontId::monospace(12.),
                    ink,
                );
                response.on_hover_text(if let Some(s) = s {
                    format!(
                        "Field {:.1}% · RMS {:.2} µm · GEO {:.2} µm · Airy {:.2} µm\nClick to {} enlarged view",
                        100. * i as f64 / STEPS as f64,
                        s.fit.rms(0.) * 1000.,
                        s.geo_radius_mm() * 1000.,
                        s.airy_radius_mm() * 1000.,
                        if self.enlarged == Some(i) { "close" } else { "open" }
                    )
                } else {
                    "Blocked field position".into()
                });
            }
        });
        radius
    }
    fn refresh(&mut self, ui: &mut Ui, p: &Project, end: V) -> bool {
        if self.key.as_ref().is_none_or(|(q, v)| p != q || *v != end) {
            self.key = Some((p.clone(), end));
            let project = p.clone();
            self.job = Some(Task::start_unbounded(
                BackgroundJobs::global(),
                move |stop| measure(&project, end, STEPS, 768, stop),
            ));
        }
        if let Some(job) = &self.job {
            if let Some(r) = job.poll() {
                self.job = None;
                self.spots = r.ok().flatten().unwrap_or_default();
                self.transfer = None;
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(15));
                if self.spots.is_empty() {
                    ui.weak("Tracing pupil…");
                    return false;
                }
                return true;
            }
        }
        if self.spots.is_empty() {
            ui.weak("Could not trace this layout.");
            return false;
        }
        true
    }
    fn field_charts(&mut self, ui: &mut Ui, h: f32) {
        let series = |f: fn(&Spot) -> f64| {
            self.spots
                .iter()
                .map(|v| v.as_ref().map_or(f64::NAN, f))
                .collect()
        };
        panels(
            ui,
            &mut self.field_tab,
            ["Curvature", "Distortion", "Throughput"],
            |ui, k| {
                let (title, lines) = match k {
                    0 => (
                        "Field curvature · best focus in mm",
                        vec![
                            (AQUA, "Horizontal", series(|s| s.fit.split().x)),
                            (GOLD, "Vertical", series(|s| s.fit.split().y)),
                        ],
                    ),
                    1 => (
                        "Radial distortion · %",
                        vec![(AQUA, "Distortion", series(|s| s.distortion))],
                    ),
                    _ => (
                        "Pupil throughput · %",
                        vec![(GOLD, "Throughput", series(|s| s.throughput * 100.))],
                    ),
                };
                let at = Chart {
                    title,
                    lines,
                    x: "Field %",
                    range: [0., 100.],
                    cursor: Some(self.index as f64 * 100. / STEPS as f64),
                }
                .draw(ui, h);
                if let Some(x) = at {
                    self.index = (x * STEPS as f64 / 100.).round() as usize;
                }
            },
        );
    }
}
const COLORS: [Color32; 3] = [
    Color32::from_rgb(248, 104, 96),
    Color32::from_rgb(86, 219, 138),
    Color32::from_rgb(105, 164, 255),
];
fn paint_spot(ui: &Ui, s: &Spot, r: Rect, radius: f64, psf: bool) {
    let painter = ui.painter_at(r);
    let offset = |p: V| vec2(p.x as f32, p.y as f32) * (r.width() * 0.5 / radius as f32);
    let mut bins = [0_f32; 32 * 32];
    for sample in &s.samples {
        let pos = r.center() + offset(sample.hit.point - s.fit.center);
        if !psf {
            let color = if s.color_shift.is_nan() {
                AQUA
            } else {
                COLORS[sample.channel]
            };
            painter.circle_filled(pos, 1., view::trace_color(ui, color).gamma_multiply(0.45));
        } else if r.contains(pos) {
            let grid = (pos - r.min) * (32. / r.width());
            bins[(grid.x as usize).min(31) + 32 * (grid.y as usize).min(31)] +=
                sample.hit.light.i as f32;
        }
    }
    if psf {
        let max = bins.iter().copied().fold(1e-9, f32::max);
        let step = r.width() / 32.;
        for (i, v) in bins.into_iter().enumerate().filter(|(_, v)| *v > 0.) {
            let a = (v / max).sqrt();
            let top = r.min + vec2((i % 32) as f32, (i / 32) as f32) * step;
            painter.rect_filled(
                Rect::from_min_size(top, vec2(step, step)),
                0.,
                Color32::from_rgb((255. * a) as u8, (230. * a) as u8, (115. * a.sqrt()) as u8),
            );
        }
    }
    let airy_px = (s.airy_radius_mm() / radius) as f32 * r.width() * 0.5;
    if airy_px > 1.5 {
        let ring = view::trace_color(ui, Color32::WHITE).gamma_multiply(0.75);
        let segs = 32;
        for k in (0..segs).step_by(2) {
            let a0 = k as f32 * std::f32::consts::TAU / segs as f32;
            let a1 = (k + 1) as f32 * std::f32::consts::TAU / segs as f32;
            painter.line_segment(
                [
                    r.center() + vec2(a0.cos(), a0.sin()) * airy_px,
                    r.center() + vec2(a1.cos(), a1.sin()) * airy_px,
                ],
                (1.1, ring),
            );
        }
    }
}
fn details(
    ui: &mut Ui,
    s: &Spot,
    h: f32,
    fmax: f64,
    transfer: &[V],
    selected: &mut usize,
) -> Option<f64> {
    let m = s.fit;
    let span = (m.focus().abs() * 1.6).clamp(0.5, 500.);

    let mut offset = None;
    panels(
        ui,
        selected,
        ["MTF", "Through focus", "Aberrations"],
        |ui, i| match i {
            0 => {
                Chart {
                    title: "MTF · contrast %",
                    x: "Cycles / mm",
                    range: [0., fmax],
                    cursor: None,
                    lines: vec![
                        (AQUA, "Horizontal", transfer.iter().map(|v| v.x).collect()),
                        (GOLD, "Vertical", transfer.iter().map(|v| v.y).collect()),
                    ],
                }
                .draw(ui, h);
            }
            1 => {
                offset = Chart {
                    title: "Through focus · RMS µm",
                    x: "Shift mm",
                    range: [-span, span],
                    cursor: Some(0.),
                    lines: vec![(
                        AQUA,
                        "RMS radius",
                        (0..=100)
                            .map(|i| 1000. * m.rms(span * (i as f64 / 50. - 1.)))
                            .collect(),
                    )],
                }
                .draw(ui, h);
            }
            _ => {
                ui.strong("Aberration estimates");
                let mut row = |name: &str, v: f64| {
                    if v.is_finite() {
                        metric(ui, name, format!("{v:+.3} mm"));
                    }
                };
                row("Astigmatic separation", m.split().x - m.split().y);
                row("Edge − inner focus", s.spherical().unwrap_or(f64::NAN));
                row("Coma · asymmetry", s.asymmetry().norm());
                row("Lateral color", s.color_shift);
                row("Axial color", s.axial_color);
            }
        },
    );
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(format!("Focus here  {:+.3} mm", m.focus()))
            .clicked()
        {
            offset = Some(m.focus());
        }
        if *selected == 1 {
            ui.weak("Click through focus to move the plate.");
        } else {
            ui.weak("Click a field plot to inspect that field position.");
        }
    });
    ui.weak("Geometric point spread · MTF includes equivalent circular diffraction limit.");
    offset
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_panel_retains_prior_spots_while_job_is_pending() {
        let mut p = super::super::super::presets::make(0, 0);
        p.imaging.active = true;
        let precomputed = measure(&p, V::new(0., p.scene[0].half), STEPS, 32, &false.into())
            .expect("preset should trace spots");

        let mut panel = QualityPanel {
            key: Some((p.clone(), V::new(0., p.scene[0].half))),
            spots: precomputed,
            ..Default::default()
        };
        let initial_len = panel.spots.len();

        // Trigger a key mismatch so refresh spawns a new background job.
        p.scene[2].pos.x += 5.;
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000., 600.))),
            ..Default::default()
        };
        let mut retained = false;
        let mut out = ctx.run_ui(raw.take(), |ui| {
            retained = panel.refresh(ui, &p, V::new(0., p.scene[0].half));
        });
        out.textures_delta.clear();
        assert!(retained || panel.job.is_none());
        assert_eq!(panel.spots.len(), initial_len);
    }
}
