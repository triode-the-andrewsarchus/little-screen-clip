//! Reciprocal period/frequency/wavelength conversion and wave interference.
mod boundary;
mod tank;
use super::{accent, choices, field, format_unit, value};
use crate::tools::view::value_slider;
use egui::{Align2, Color32, FontId, Sense, Stroke, Ui, pos2, vec2};
use std::f64::consts::TAU;

const C: f64 = 299_792_458.;
const PREFIXES: [(&str, f64); 11] = [
    ("f", 1e-15),
    ("p", 1e-12),
    ("n", 1e-9),
    ("µ", 1e-6),
    ("m", 1e-3),
    ("", 1.),
    ("k", 1e3),
    ("M", 1e6),
    ("G", 1e9),
    ("T", 1e12),
    ("P", 1e15),
];

pub(super) const PAGES: &[&str] = &["Wavelength", "Ripple tank", "Doppler", "Refraction"];

pub(super) struct Waves {
    pub(super) page: crate::tools::standalone::Page,
    tank: tank::Tank,
    boundary: boundary::Boundary,
    medium: usize,
    temperature: f64,
    refractive_index: f64,
    custom: f64,
    known: usize,
    input: f64,
    prefix: usize,
    relative: f64,
    reflection: f64,
    phase: f64,
    running: bool,
    travel: f64,
    length: f64,
}
impl Default for Waves {
    fn default() -> Self {
        Self {
            page: Default::default(),
            tank: Default::default(),
            boundary: Default::default(),
            medium: 0,
            temperature: 20.,
            refractive_index: 1.5,
            custom: 5000.,
            known: 0,
            input: 440.,
            prefix: 5,
            relative: 0.25,
            reflection: 0.,
            phase: 0.,
            running: false,
            travel: 1.,
            length: 4.,
        }
    }
}

pub(super) fn air_speed(celsius: f64) -> f64 {
    (1.4 * 287.05 * (273.15 + celsius)).sqrt()
}

impl Waves {
    fn speed(&self) -> f64 {
        match self.medium {
            0 => air_speed(self.temperature),
            1 => 1482.,
            2 => C,
            3 => C / self.refractive_index,
            _ => self.custom,
        }
    }

    fn frequency(&self) -> f64 {
        let n = self.input * PREFIXES[self.prefix].1;
        match self.known {
            0 => n,
            1 => self.speed() / n,
            _ => 1. / n,
        }
    }

    fn solve_from(&mut self, known: usize) {
        let f = self.frequency();
        let val = match known {
            0 => f,
            1 => self.speed() / f,
            _ => 1. / f,
        };
        self.prefix = PREFIXES.iter().rposition(|(_, p)| val >= *p).unwrap_or(0);
        self.input = val / PREFIXES[self.prefix].1;
        self.known = known;
    }

    fn source(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            choices(
                ui,
                &mut self.medium,
                &["Dry air", "Water", "Vacuum", "Dielectric", "Custom"],
            );
            match self.medium {
                0 => field(
                    ui,
                    "Temperature",
                    &mut self.temperature,
                    -80.0..=80.,
                    "°C",
                    0.1,
                ),
                1 => {
                    ui.weak("Fresh water · 20 °C");
                }
                2 => {
                    ui.weak("Electromagnetic waves");
                }
                3 => field(
                    ui,
                    "Refractive index",
                    &mut self.refractive_index,
                    1.0..=100.,
                    "",
                    0.001,
                ),
                _ => field(
                    ui,
                    "Wave speed",
                    &mut self.custom,
                    0.000001..=1e10,
                    "m/s",
                    0.5,
                ),
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.weak("Known");
            for (i, label) in ["Frequency", "Wavelength", "Period"].iter().enumerate() {
                if ui.selectable_label(self.known == i, *label).clicked() && i != self.known {
                    self.solve_from(i);
                }
            }
            let suffix = ["Hz", "m", "s"][self.known];
            let speed = 0.005 * self.input;
            ui.add(
                egui::DragValue::new(&mut self.input)
                    .range(1e-12..=1e16)
                    .speed(speed)
                    .max_decimals(12),
            );
            ui.separator();
            for (i, (prefix, _)) in PREFIXES.iter().enumerate() {
                ui.selectable_value(&mut self.prefix, i, format!("{prefix}{suffix}"));
            }
        });
    }

    pub(super) fn show(&mut self, ui: &mut Ui) {
        if !self.page.fixed {
            choices(ui, &mut self.page.index, PAGES);
            ui.separator();
        }
        if self.page.index == 3 {
            return self.boundary.refraction(ui);
        }
        self.source(ui);
        let speed = self.speed();
        let f = self.frequency();
        let lambda = speed / f;
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            value(ui, "Speed", format_unit(speed, "m/s"));
            value(ui, "Frequency", format_unit(f, "Hz"));
            value(ui, "Wavelength", format_unit(lambda, "m"));
            value(ui, "Period", format_unit(1. / f, "s"));
        });
        if self.page.index == 1 {
            return self.tank.show(ui, lambda);
        }
        if self.page.index == 2 {
            return self.boundary.doppler(ui, speed, f, self.medium);
        }
        ui.horizontal_wrapped(|ui| {
            value(ui, "Quarter wave", format_unit(lambda * 0.25, "m"));
            value(ui, "Half wave", format_unit(lambda * 0.5, "m"));
            if matches!(self.medium, 2 | 3) {
                value(
                    ui,
                    "Photon energy",
                    format_unit(6.62607015e-34 * f / 1.602176634e-19, "eV"),
                );
            }
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            for (name, amplitude) in [
                ("Traveling", 0.),
                ("Standing", 1.),
                ("Inverted reflection", -1.),
            ] {
                if ui
                    .selectable_label(self.reflection == amplitude, name)
                    .clicked()
                {
                    self.reflection = amplitude;
                }
            }
            value_slider(ui, "−8.88", &mut self.reflection, 0., |val| {
                egui::Slider::new(val, -1.0..=1.).text("Reflection")
            });
            ui.toggle_value(&mut self.running, "Animate");
            if !self.running {
                value_slider(ui, "8.88", &mut self.phase, 0., |val| {
                    egui::Slider::new(val, 0.0..=1.).text("Cycle")
                });
            }
        });
        self.plot(ui, lambda);
        ui.horizontal_wrapped(|ui| {
            value(ui, "Probe", format_unit(self.relative * lambda, "m"));
            value(ui, "Amplitude", format!("{:.4}", self.at(self.relative)));
            value(ui, "Travel time", format_unit(self.relative / f, "s"));
            ui.weak(if self.running {
                "½ cycle per second"
            } else {
                "Drag the probe"
            });
        });
        ui.separator();
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.horizontal(|ui| {
                ui.strong("Propagation delay");
                field(ui, "Path length", &mut self.travel, 0.0..=1e12, "m", 0.01);
            });
            value(ui, "One way", format_unit(self.travel / speed, "s"));
            value(ui, "Round trip", format_unit(2. * self.travel / speed, "s"));
            value(
                ui,
                "Phase lag",
                format!("{:.2}°", (self.travel / lambda).fract() * 360.),
            );
            let ui = &mut cols[1];
            ui.horizontal(|ui| {
                ui.strong("Resonance");
                field(ui, "Length", &mut self.length, 0.000001..=1e6, "m", 0.01);
            });
            value(
                ui,
                "Half-wave",
                format_unit(speed / (2. * self.length), "Hz"),
            );
            value(
                ui,
                "Quarter-wave",
                format_unit(speed / (4. * self.length), "Hz"),
            );
            ui.weak("Ideal boundaries, without end corrections");
        });
    }

    fn at(&self, x: f64) -> f64 {
        (TAU * (x - self.phase)).sin() + self.reflection * (TAU * (x + self.phase)).sin()
    }

    fn plot(&mut self, ui: &mut Ui, lambda: f64) {
        if self.running {
            self.phase = (self.phase + 0.5 * ui.input(|i| i.stable_dt.min(0.1)) as f64).fract();
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }
        let (bounds, r) = ui.allocate_exact_size(
            vec2(
                ui.available_width(),
                (ui.clip_rect().height() - 396.).clamp(130., 380.),
            ),
            Sense::click_and_drag(),
        );
        let area = bounds.shrink2(vec2(35., 18.));
        let p = ui.painter_at(bounds);
        p.rect_filled(bounds, 6., ui.visuals().extreme_bg_color);
        if let Some(pos) = r.interact_pointer_pos() {
            self.relative = (2. * (pos.x - area.left()) / area.width()).clamp(0., 2.) as f64;
        }
        let point = |x: f64, y: f64| {
            pos2(
                area.left() + x as f32 * area.width() / 2.,
                area.center().y - y as f32 * area.height() / 4.,
            )
        };
        let muted = ui.visuals().weak_text_color();
        for i in 0..=4 {
            let n = f64::from(i) / 2.;
            let pos = point(n, 0.);
            p.vline(pos.x, area.y_range(), (1., muted.gamma_multiply(0.4)));
            p.text(
                pos2(pos.x, bounds.bottom() - 2.),
                Align2::CENTER_BOTTOM,
                format!("{n}λ"),
                FontId::monospace(11.),
                muted,
            );
        }
        for i in -2..=2 {
            let y = point(0., f64::from(i)).y;
            p.hline(
                area.x_range(),
                y,
                (1., muted.gamma_multiply(if i == 0 { 0.65 } else { 0.16 })),
            );
            p.text(
                pos2(area.left() - 7., y),
                Align2::RIGHT_CENTER,
                i,
                FontId::monospace(11.),
                muted,
            );
        }
        let trace = (0..=400)
            .map(|i| {
                let x = f64::from(i) / 200.;
                point(x, self.at(x))
            })
            .collect();
        p.add(egui::Shape::line(trace, Stroke::new(2., accent(ui))));
        let mark = point(self.relative, self.at(self.relative));
        let ink = crate::tools::view::trace_color(ui, Color32::from_rgb(244, 168, 55));
        p.vline(mark.x, area.y_range(), (1., ink));
        p.circle_filled(mark, 4.5, ink);
        p.text(
            pos2(
                mark.x.clamp(area.left() + 45., area.right() - 45.),
                bounds.top() + 2.,
            ),
            Align2::CENTER_TOP,
            format_unit(self.relative * lambda, "m"),
            FontId::monospace(12.),
            ink,
        );
    }
}

#[test]
fn reciprocal_inputs_keep_wave_and_units() {
    let mut wave = Waves::default();
    assert!((wave.speed() - 343.23).abs() < 0.1);
    for k in [1, 2, 0] {
        wave.solve_from(k);
        assert!((wave.frequency() - 440.).abs() < 1e-9);
    }
    wave.medium = 2;
    wave.input = 500.;
    wave.prefix = 9;
    assert_eq!(
        format_unit(wave.speed() / wave.frequency(), "m"),
        "599.58492 nm"
    );
}
