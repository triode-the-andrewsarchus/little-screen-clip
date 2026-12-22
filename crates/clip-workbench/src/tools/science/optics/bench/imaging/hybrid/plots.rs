use super::{
    super::plots::{AQUA, Chart, GOLD},
    Sensor,
    measure::{Bundle, Focus, Profile},
};
use clip_optics::{C, pupil::LABELS};
use egui::{Color32, Ui};
const ROSE: Color32 = Color32::from_rgb(238, 125, 155);
const VIOLET: Color32 = Color32::from_rgb(151, 155, 246);

pub(super) fn energy(ui: &mut Ui, f: &Focus, h: f32, zoom: usize) {
    let step = 1000. * f.wave.psf.grid().pitch_mm();
    let radius = |q: f64| {
        f.energy.iter().position(|&a| a >= q).map_or_else(
            || "outside grid".to_owned(),
            |i| format!("≤{:.2} µm", i as f64 * step),
        )
    };
    ui.weak(format!(
        "Energy within radius · 50% {} · 80% {} · 90% {}   |   Geometric rays in frame {:.2}%",
        radius(0.5),
        radius(0.8),
        radius(0.9),
        100. * f.geo.contained
    ));
    let last = ((f.energy.len() - 1) / zoom).max(8);
    Chart {
        title: "Encircled energy · %",
        x: "Radius · µm",
        range: [0., step * last as f64],
        cursor: None,
        lines: vec![(
            AQUA,
            "Wave",
            f.energy[..=last].iter().map(|p| 100. * p).collect(),
        )],
    }
    .draw(ui, h);
}

pub(super) fn zernike(ui: &mut Ui, f: &Focus) {
    let Some(aberration) = &f.fit else {
        ui.weak("Insufficient pupil coverage for a stable Zernike fit.");
        return;
    };
    ui.weak("Zernike fit on the entrance disk · µm · normalized modes · piston and angular tilt removed first");
    let peak = aberration.0.iter().map(|a| a.abs()).fold(1e-10, f64::max);
    let n = (ui.available_width() / 245.).floor().clamp(1., 3.) as usize;
    ui.columns(n, |cols| {
        for (i, (v, label)) in aberration.0.iter().zip(LABELS).enumerate() {
            let col = i * n / LABELS.len();
            cols[col].horizontal(|ui| {
                ui.monospace(format!("{v:+.5}"));
                let (rect, _) = ui.allocate_exact_size(egui::vec2(46., 10.), egui::Sense::hover());
                let center = rect.center();
                let length = 0.5 * rect.width() * (v / peak) as f32;
                ui.painter().line_segment(
                    [center, center + egui::vec2(length, 0.)],
                    (5., if *v > 0. { AQUA } else { GOLD }),
                );
                ui.painter().vline(
                    center.x,
                    rect.y_range(),
                    (1., ui.visuals().weak_text_color()),
                );
                ui.label(label);
            });
        }
    });
}

fn phase(z: C) -> f64 {
    if z.norm() < 1e-6 {
        f64::NAN
    } else {
        z.arg().to_degrees()
    }
}

pub(super) fn transfer(ui: &mut Ui, p: &Profile, s: Sensor, cycles: &mut f64, h: f32) {
    let cut = |width: f64, k: usize, map: fn(C) -> f64| {
        (0..=160)
            .map(|i| map(p.at(p.cutoff * i as f64 / 160., width)[k]))
            .collect()
    };
    let response = |width, k| cut(width, k, |z| 100. * z.norm());
    let mtf = Chart {
        title: "MTF · %",
        x: "lp/mm",
        range: [0., p.cutoff],
        cursor: Some(*cycles),
        lines: vec![
            (AQUA, "H", response(0., 0)),
            (GOLD, "V", response(0., 1)),
            (VIOLET, "H × pixel", response(s.width_mm(), 0)),
            (ROSE, "V × pixel", response(s.width_mm(), 1)),
        ],
    };
    let ptf = Chart {
        title: "Optical phase · °",
        x: "lp/mm",
        range: [0., p.cutoff],
        cursor: Some(*cycles),
        lines: vec![
            (AQUA, "H", cut(0., 0, phase)),
            (GOLD, "V", cut(0., 1, phase)),
        ],
    };
    if ui.available_width() >= 560. {
        ui.columns(2, |cols| {
            let a = mtf.draw_scrub(&mut cols[0], h);
            let b = ptf.draw_scrub(&mut cols[1], h);
            if let Some(v) = a.or(b) {
                *cycles = v;
            }
        });
    } else {
        if let Some(v) = mtf.draw_scrub(ui, h) {
            *cycles = v;
        }
        if let Some(v) = ptf.draw_scrub(ui, h) {
            *cycles = v;
        }
    }
}

pub(super) fn fans(ui: &mut Ui, b: &Bundle, z: f64, h: f32) {
    if b.fan.obscured() {
        ui.weak("The chief ray is blocked. Open the central stop to reference the ray fans.");
        return;
    }
    ui.weak("Ray intercept and axial crossing relative to the chief ray at the virtual plate · gaps indicate vignetting or parallel rays");
    for (longitudinal, title) in [(false, "Transverse · µm"), (true, "Longitudinal · mm")] {
        Chart {
            title,
            x: "Normalized pupil",
            range: [-1., 1.],
            cursor: None,
            lines: vec![
                (AQUA, "Horizontal", b.fan.aberration(0, z, longitudinal)),
                (GOLD, "Vertical", b.fan.aberration(1, z, longitudinal)),
            ],
        }
        .draw(ui, h);
    }
}

struct Samples<'a> {
    title: &'a str,
    axis: &'a str,
    span: f64,
    profiles: Vec<Option<&'a Profile>>,
}

impl Samples<'_> {
    fn show(&self, ui: &mut Ui, h: f32, cursor: &mut f64, cycles: f64, s: Sensor) {
        let series = |f: &dyn Fn(&Profile) -> f64| {
            self.profiles
                .iter()
                .map(|p| p.map_or(f64::NAN, f))
                .collect::<Vec<_>>()
        };
        let mtf = |p: &Profile, k: usize| p.at(cycles, s.width_mm())[k].norm();
        let sampled = |p: &Profile, v: f64| {
            if p.stats.aliased() {
                f64::NAN
            } else {
                100. * v
            }
        };
        let range = [-self.span, self.span];
        let a = Chart {
            title: self.title,
            x: self.axis,
            range,
            cursor: Some(*cursor),
            lines: vec![
                (AQUA, "H", series(&|p| sampled(p, mtf(p, 0)))),
                (GOLD, "V", series(&|p| sampled(p, mtf(p, 1)))),
                (VIOLET, "Sampled Strehl", series(&|p| sampled(p, p.strehl))),
            ],
        };
        let b = Chart {
            title: "Wavefront error · µm",
            x: self.axis,
            range,
            cursor: Some(*cursor),
            lines: vec![
                (AQUA, "RMS", series(&|p| p.stats.rms_um)),
                (GOLD, "PV", series(&|p| p.stats.peak_to_valley_um)),
            ],
        };
        if ui.available_width() >= 560. {
            ui.columns(2, |cols| {
                let x = a.draw_scrub(&mut cols[0], h);
                let y = b.draw_scrub(&mut cols[1], h);
                if let Some(v) = x.or(y) {
                    *cursor = v;
                }
            });
        } else {
            if let Some(v) = a.draw_scrub(ui, h) {
                *cursor = v;
            }
            if let Some(v) = b.draw_scrub(ui, h) {
                *cursor = v;
            }
        }
    }
}

pub(super) fn survey(ui: &mut Ui, b: &Bundle, h: f32, panel: &mut super::Panel, s: Sensor) {
    ui.weak(format!("Drag either plot to measure here · H/V include pixel aperture at {:.2} lp/mm. Gaps mark blocked or undersampled points.",panel.cycles));
    ui.label(format!(
        "Across the physical plate · {} positions · {}² grid",
        b.fields.len(),
        b.key.side.min(128)
    ));
    Samples {
        title: "Field MTF · %",
        axis: "Field fraction",
        span: 1.,
        profiles: b.fields.iter().map(Option::as_ref).collect(),
    }
    .show(ui, h, &mut panel.fraction, panel.cycles, s);
    ui.label(format!(
        "Through focus at the selected field · {} positions · {}² grid",
        b.focus.len(),
        b.scan_side
    ));
    Samples {
        title: "Focus MTF · %",
        axis: "Shift · mm",
        span: b.span_mm,
        profiles: b.focus.iter().map(Some).collect(),
    }
    .show(ui, h, &mut panel.z_mm, panel.cycles, s);
}
