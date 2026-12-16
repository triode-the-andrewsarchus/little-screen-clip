use super::{
    super::{Kind, Project, V, view},
    plots::{AQUA, Chart, GOLD},
    spots::{Spot, measure},
};
use crate::BackgroundJobs;
use egui::{Align2, Color32, FontId, Rect, Sense, Ui, vec2};
use little_clip_core::jobs::task::Task;
use std::time::Duration;

#[derive(Default)]
pub(in super::super) struct QualityPanel {
    key: Option<(Project, V)>,
    job: Option<Task<Option<Vec<Option<Spot>>>>>,
    spots: Vec<Option<Spot>>,
    direction: usize,
    index: usize,
    psf: bool,
    transfer: Option<(usize, Vec<V>)>,
}
const STEPS: usize = 8;
impl QualityPanel {
    pub fn show(&mut self, ui: &mut Ui, p: &mut Project, aspect: f64, h: f32) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Field");
            for (i, label) in ["Vertical", "Horizontal", "Diagonal"].iter().enumerate() {
                ui.selectable_value(&mut self.direction, i, *label);
            }
            ui.separator();
            ui.selectable_value(&mut self.psf, false, "Spot diagram");
            ui.selectable_value(&mut self.psf, true, "Point spread");
            ui.weak("Select a field position below");
        });
        let end = [V::new(0., 1.), V::new(aspect, 0.), V::new(aspect, 1.)][self.direction]
            * p.scene[0].half;
        if !self.refresh(ui, p, end) {
            return;
        }
        let row_h = (h * 0.21).clamp(100., 220.);
        let radius = self
            .spots
            .iter()
            .flatten()
            .map(|s| s.fit.rms(0.) * 2.4)
            .fold(0.005, f64::max);
        ui.horizontal(|ui| {
            let width = (ui.available_width() - ui.spacing().item_spacing.x * STEPS as f32)
                / (STEPS + 1) as f32;
            for (i, s) in self.spots.iter().enumerate() {
                let (r, response) = ui.allocate_exact_size(vec2(width, row_h), Sense::click());
                if response.clicked() {
                    self.index = i;
                }
                let painter = ui.painter_at(r);
                painter.rect_filled(r, 5., view::plot_bg(ui));
                if i == self.index || response.hovered() {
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
                    let scale = (r.width() - 8.).min(r.height() - 48.);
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
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.weak(format!(
                "RMS radius   ·   frame ±{:.2} µm   ·   source plane",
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
        let dh = (h - row_h - 190.).max(300.) / 2.;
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
            let offset = details(ui, s, dh, max, &self.transfer.as_ref().unwrap().1);
            if let Some(z) = offset {
                let plate = p.scene.iter_mut().find(|v| v.kind == Kind::Plate).unwrap();
                plate.pos = (plate.pos + plate.axis() * z).map(|x| x.clamp(-10000., 10000.));
            }
        } else {
            ui.weak("This field is blocked. Check the source cone, alignment and apertures.");
        }
        self.field_charts(ui, dh);
    }
    fn refresh(&mut self, ui: &mut Ui, p: &Project, end: V) -> bool {
        if self.key.as_ref().is_none_or(|(q, v)| p != q || *v != end) {
            self.key = Some((p.clone(), end));
            let project = p.clone();
            self.job = Some(Task::start_unbounded(
                BackgroundJobs::global(),
                move |stop| measure(&project, end, STEPS, 768, stop),
            ));
            self.spots.clear();
            self.transfer = None;
        }
        if let Some(job) = &self.job {
            if let Some(r) = job.poll() {
                self.job = None;
                self.spots = r.ok().flatten().unwrap_or_default();
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(15));
                ui.weak("Tracing pupil…");
                return false;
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
        let charts = [
            (
                "Field curvature · best focus in mm",
                vec![
                    (AQUA, series(|s| s.fit.split().x)),
                    (GOLD, series(|s| s.fit.split().y)),
                ],
            ),
            (
                "Radial distortion · %",
                vec![(AQUA, series(|s| s.distortion))],
            ),
            (
                "Pupil throughput · %",
                vec![(GOLD, series(|s| s.throughput * 100.))],
            ),
        ];
        ui.columns(3, |cols| {
            for (ui, (title, lines)) in cols.iter_mut().zip(charts) {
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
            }
        });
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
                sample.hit.flux as f32;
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
}
fn details(ui: &mut Ui, s: &Spot, h: f32, fmax: f64, transfer: &[V]) -> Option<f64> {
    let m = s.fit;
    let span = (m.focus().abs() * 1.6).clamp(0.5, 500.);

    let mut offset = None;
    ui.columns(3, |cols| {
        Chart {
            title: "MTF · contrast %",
            x: "Cycles / mm",
            range: [0., fmax],
            cursor: None,
            lines: vec![
                (AQUA, transfer.iter().map(|v| v.x).collect()),
                (GOLD, transfer.iter().map(|v| v.y).collect()),
            ],
        }
        .draw(&mut cols[0], h);
        offset = Chart {
            title: "Through focus · RMS µm",
            x: "Shift mm",
            range: [-span, span],
            cursor: Some(0.),
            lines: vec![(
                AQUA,
                (0..=100)
                    .map(|i| 1000. * m.rms(span * (i as f64 / 50. - 1.)))
                    .collect(),
            )],
        }
        .draw(&mut cols[1], h);
        let ui = &mut cols[2];
        ui.strong("Aberration estimates");
        let mut row = |name: &str, v: f64| {
            if v.is_finite() {
                ui.horizontal(|ui| {
                    ui.weak(name);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.monospace(format!("{v:+.3} mm"))
                    });
                });
            }
        };
        row("Astigmatic separation", m.split().x - m.split().y);
        row("Edge − inner focus", s.spherical().unwrap_or(f64::NAN));
        row("Coma · asymmetry", s.asymmetry().norm());
        row("Lateral color", s.color_shift);
        row("Axial color", s.axial_color);
    });
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(format!("Focus here  {:+.3} mm", m.focus()))
            .clicked()
        {
            offset = Some(m.focus());
        }
        ui.weak("Click through focus to move the plate. Click a field plot to inspect that point.");
    });
    ui.weak("Geometric point spread · MTF includes an equivalent circular diffraction limit · Color compares red and blue.");
    offset
}
