//! Small-signal Thiele/Small model. The rear radiation of the port is added
//! to the front of the driver. The normalizing gain is the mass-limited band.
use super::{accent, choices, field, value};
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};
use num_complex::Complex64 as C;
use std::f64::consts::{PI, TAU};

const SPEED: f64 = 343.2;
const RHO: f64 = 1.204;
const COMPARE: Color32 = Color32::from_rgb(231, 151, 61);
const N: usize = 320;

#[derive(Clone, Copy)]
struct Model {
    fs: f64,
    vas: f64,
    qts: f64,
    qes: f64,
    sd: f64,
    xmax: f64,
    power: f64,
    net: f64,
    fb: f64,
    ql: f64,
    diameter: f64,
    ports: u8,
    vented: bool,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            fs: 27.,
            vas: 70.,
            qts: 0.40,
            qes: 0.45,
            sd: 330.,
            xmax: 12.,
            power: 100.,
            net: 48.,
            fb: 31.,
            ql: 7.,
            diameter: 80.,
            ports: 1,
            vented: true,
        }
    }
}

struct Point {
    db: f64,
    excursion: f64,
    velocity: f64,
}

impl Point {
    fn read(&self, metric: usize) -> f64 {
        match metric {
            0 => self.db,
            1 => self.excursion,
            _ => self.velocity,
        }
    }
}

impl Model {
    fn area(self) -> f64 {
        PI * (self.diameter / 2000.).powi(2) * f64::from(self.ports)
    }
    fn length(self) -> f64 {
        // One flanged and one free end. Length and diameter in mm, volume in L.
        1e6 * self.area() * (SPEED / (TAU * self.fb)).powi(2) / self.net - 0.732 * self.diameter
    }
    fn qtc(self) -> f64 {
        self.qts * (1. + self.vas / self.net).sqrt()
    }
    fn response(self, frequency: f64) -> Point {
        let omega = TAU * self.fs;
        let s = C::new(0., frequency / self.fs);
        let h = if self.vented { self.fb / self.fs } else { 0. };
        let pole = s * s + s * (h / self.ql) + h * h;
        let load = s * s / pole;
        let cone = 1. / (s * s + s / self.qts + 1. + load * (self.vas / self.net));
        let pressure = s * s * cone * load;
        let sd = self.sd * 1e-4;
        let mass = RHO * SPEED.powi(2) * sd.powi(2) / (self.vas * 0.001 * omega.powi(2));
        // P is equivalent RMS voltage squared over Re, before motional impedance.
        let peak_force = (2. * self.power * mass * omega / self.qes).sqrt();
        let peak_m = peak_force * cone.norm() / (mass * omega.powi(2));
        let velocity = TAU * frequency * sd * peak_m * (h * h / pole).norm() / self.area();
        Point {
            db: 20. * pressure.norm().log10(),
            excursion: peak_m * 1000.,
            velocity,
        }
    }

    fn curve(self) -> Vec<Point> {
        (0..=N)
            .map(|i| self.response(freq(i as f64 / N as f64)))
            .collect()
    }
}

fn freq(t: f64) -> f64 {
    5. * 60_f64.powf(t)
}
fn f3(curve: &[Point]) -> Option<f64> {
    let i = curve
        .windows(2)
        .rposition(|p| p[0].db < -3. && p[1].db >= -3.)?;
    let fraction = (-3. - curve[i].db) / (curve[i + 1].db - curve[i].db);
    Some(freq((i as f64 + fraction) / N as f64))
}

pub(super) struct Cabinet {
    model: Model,
    saved: Option<Model>,
    controls: usize,
    metric: usize,
    cursor: f64,
    width: f64,
    height: f64,
    wall: f64,
    displacement: f64,
}

impl Default for Cabinet {
    fn default() -> Self {
        Self {
            model: Model::default(),
            saved: None,
            controls: 0,
            metric: 0,
            cursor: 31.,
            width: 350.,
            height: 450.,
            wall: 18.,
            displacement: 2.5,
        }
    }
}

impl Cabinet {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.model.vented, false, "Sealed");
            ui.selectable_value(&mut self.model.vented, true, "Vented");
            ui.separator();
            field(ui, "Net box", &mut self.model.net, 0.1..=5000., "L", 0.1);
            if self.model.vented {
                field(ui, "Tuning", &mut self.model.fb, 5.0..=300., "Hz", 0.1);
            }
            if ui
                .button("Keep curve")
                .on_hover_text("Overlay this design while you adjust the box")
                .clicked()
            {
                self.saved = Some(self.model);
            }
            if self.saved.is_some() && ui.button("Clear overlay").clicked() {
                self.saved = None;
            }
            if ui.button("Reset").clicked() {
                *self = Self::default();
            }
        });
        ui.separator();
        ui.horizontal_top(|ui| {
            let width = (ui.available_width() * 0.32).clamp(285., 410.);
            ui.allocate_ui_with_layout(
                vec2(width, 0.),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    choices(ui, &mut self.controls, &["Driver", "Enclosure"]);
                    ui.separator();
                    if self.controls == 0 {
                        self.driver(ui);
                    } else {
                        self.geometry(ui);
                    }
                },
            );
            ui.vertical(|ui| self.results(ui));
        });
        ui.separator();
        ui.weak("One driver · small-signal prediction · 20 °C air · ignores inductance, room gain, port compression and thermal limits.");
    }

    fn driver(&mut self, ui: &mut Ui) {
        let m = &mut self.model;
        field(ui, "Fs · resonance", &mut m.fs, 1.0..=500., "Hz", 0.1);
        field(
            ui,
            "Vas · compliance volume",
            &mut m.vas,
            0.001..=5000.,
            "L",
            0.1,
        );
        field(ui, "Qts · total Q", &mut m.qts, 0.02..=5., "", 0.005);
        field(ui, "Qes · electrical Q", &mut m.qes, 0.02..=10., "", 0.005);
        field(ui, "Sd · cone area", &mut m.sd, 1.0..=5000., "cm²", 0.5);
        field(ui, "Xmax · one way", &mut m.xmax, 0.01..=120., "mm", 0.1);
        field(ui, "Input · V² / Re", &mut m.power, 0.01..=20000., "W", 0.5);
        ui.separator();
        if m.qes <= m.qts {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Qes must exceed Qts. Check the driver data.",
            );
        }
        ui.weak("Example driver · enter your Thiele/Small data");
        if m.qts < 1. / 2_f64.sqrt() && ui.button("Set sealed Qtc to 0.707").clicked() {
            m.net = (m.vas / (0.5 / m.qts.powi(2) - 1.)).clamp(0.1, 5000.);
            m.vented = false;
        }
    }

    fn geometry(&mut self, ui: &mut Ui) {
        let m = &mut self.model;
        let mut port_l = 0.;
        if m.vented {
            field(ui, "Port ID", &mut m.diameter, 5.0..=500., "mm", 0.5);
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 109.).clamp(130., 209.);
                super::view::aligned(ui, w, 28., egui::Label::new("Round ports"));
                ui.add(egui::DragValue::new(&mut m.ports).range(1..=12));
            });
            field(ui, "Ql · leakage", &mut m.ql, 1.0..=100., "", 0.1);
            port_l = m.length().max(0.) * m.area();
            value(ui, "Port air volume", format!("{port_l:.2} L"));
            ui.weak("One flanged end. Add tube wall volume to the allowance.");
            ui.separator();
        }
        field(ui, "Outer width", &mut self.width, 40.0..=5000., "mm", 1.);
        field(ui, "Outer height", &mut self.height, 40.0..=5000., "mm", 1.);
        field(ui, "Panel thickness", &mut self.wall, 1.0..=150., "mm", 0.5);
        field(
            ui,
            "Driver + braces",
            &mut self.displacement,
            0.0..=500.,
            "L",
            0.1,
        );
        let w = self.width - 2. * self.wall;
        let h = self.height - 2. * self.wall;
        if w <= 0. || h <= 0. || (m.vented && m.length() <= 0.) {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Check internal dimensions and port length.",
            );
            return;
        }
        let gross = m.net + port_l + self.displacement;
        let depth = gross * 1e6 / (w * h);
        value(ui, "Gross inside", format!("{gross:.2} L"));
        value(
            ui,
            "Outer depth",
            format!("{:.1} mm", depth + 2. * self.wall),
        );
        if m.vented && (depth < m.length() + m.diameter || m.diameter > w.min(h)) {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Check port clearance. A straight port may not fit.",
            );
        }
    }

    fn results(&mut self, ui: &mut Ui) {
        let m = self.model;
        if !m.vented && self.saved.is_none() && self.metric == 2 {
            self.metric = 0;
        }
        let labels = ["Response", "Cone travel", "Port speed"];
        choices(
            ui,
            &mut self.metric,
            &labels[..if m.vented || self.saved.is_some() {
                3
            } else {
                2
            }],
        );
        let curve = m.curve();
        let overlay = self.saved.map(Model::curve);
        ui.horizontal_wrapped(|ui| {
            if let Some(cutoff) = f3(&curve) {
                value(ui, "−3 dB", format!("{cutoff:.1} Hz"));
            }
            if m.vented {
                if m.length() > 0. {
                    value(ui, "Port length", format!("{:.1} mm each", m.length()));
                } else {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "Tuning requires a nonpositive port length.",
                    );
                }
            } else {
                value(ui, "Qtc", format!("{:.3}", m.qtc()));
                value(ui, "Fc", format!("{:.1} Hz", m.fs * m.qtc() / m.qts));
            }
        });
        self.chart(ui, &curve, overlay.as_deref());
        let unit = ["dB", "mm", "m/s"][self.metric];
        ui.horizontal_wrapped(|ui| {
            ui.weak("Probe");
            ui.add(
                egui::DragValue::new(&mut self.cursor)
                    .range(5.0..=300.)
                    .speed(0.1)
                    .suffix(" Hz"),
            );
            ui.colored_label(
                accent(ui),
                format!(
                    "Current  {:.2} {unit}",
                    m.response(self.cursor).read(self.metric)
                ),
            );
            if let Some(old) = self.saved {
                ui.colored_label(
                    crate::tools::view::trace_color(ui, COMPARE),
                    format!(
                        "Saved  {:.2} {unit} · {:.1} L {}",
                        old.response(self.cursor).read(self.metric),
                        old.net,
                        if old.vented { "vented" } else { "sealed" }
                    ),
                );
            }
        });
        let peak = curve.iter().map(|p| p.excursion).fold(0., f64::max);
        let speed = curve.iter().map(|p| p.velocity).fold(0., f64::max);
        ui.horizontal_wrapped(|ui| {
            value(ui, "Peak travel", format!("{peak:.1} mm"));
            if m.vented {
                value(
                    ui,
                    "Peak port speed",
                    format!("{speed:.1} m/s · Mach {:.3}", speed / SPEED),
                );
            }
        });
        if peak > m.xmax {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "Xmax exceeded · reduce input to ≈ {:.2} W for 5–300 Hz.",
                    m.power * (m.xmax / peak).powi(2)
                ),
            );
        }
        ui.weak(match self.metric {
            0 => "Relative to the mass-limited passband. The dashed reference is −3 dB.",
            1 => "Peak displacement from rest. The dashed reference is the current Xmax.",
            _ => "Peak air velocity in each round port, assuming equal flow.",
        });
    }
    fn chart(&mut self, ui: &mut Ui, curve: &[Point], overlay: Option<&[Point]>) {
        let (outer, r) = ui.allocate_exact_size(
            vec2(
                ui.available_width(),
                (ui.clip_rect().height() - 315.).clamp(170., 520.),
            ),
            Sense::click_and_drag(),
        );
        let plot = Rect::from_min_max(outer.min + vec2(62., 16.), outer.max - vec2(26., 28.));
        let p = ui.painter_at(outer);
        p.rect_filled(outer, 6., ui.visuals().extreme_bg_color);
        let ink = ui.visuals().weak_text_color();
        let max = curve
            .iter()
            .chain(overlay.unwrap_or_default())
            .map(|p| p.read(self.metric))
            .fold(0.0, f64::max);
        let (bottom, top, threshold) = match self.metric {
            0 => (-36., (max.max(12.) / 4.).ceil() * 4., Some(-3.)),
            1 => (
                0.,
                (max.max(self.model.xmax) * 1.1).ceil(),
                Some(self.model.xmax),
            ),
            _ => (0., (max * 1.1).ceil().max(1.), None),
        };
        let x = |hz: f64| plot.left() + plot.width() * ((hz / 5.).ln() / 60_f64.ln()) as f32;
        let y = |v: f64| plot.bottom() - plot.height() * ((v - bottom) / (top - bottom)) as f32;
        for hz in [5, 10, 20, 30, 50, 80, 120, 200, 300] {
            let x = x(f64::from(hz));
            p.vline(x, plot.y_range(), (1., ink.gamma_multiply(0.21)));
            p.text(
                pos2(x, plot.bottom() + 4.),
                Align2::CENTER_TOP,
                hz,
                FontId::monospace(12.),
                ink,
            );
        }
        let unit = ["dB", "mm", "m/s"][self.metric];
        p.text(
            outer.min + vec2(4., 3.),
            Align2::LEFT_TOP,
            unit,
            FontId::monospace(12.),
            ink,
        );
        p.text(
            outer.left_bottom() + vec2(8., -8.),
            Align2::LEFT_BOTTOM,
            "Hz",
            FontId::monospace(12.),
            ink,
        );
        for i in 0..=4 {
            let v = bottom + (top - bottom) * f64::from(i) / 4.;
            p.hline(plot.x_range(), y(v), (1., ink.gamma_multiply(0.28)));
            p.text(
                pos2(plot.left() - 4., y(v)),
                Align2::RIGHT_CENTER,
                format!("{v:.1}"),
                FontId::monospace(12.),
                ink,
            );
        }
        let traces = p.with_clip_rect(p.clip_rect().intersect(plot));
        if let Some(level) = threshold {
            for seg in egui::Shape::dashed_line(
                &[pos2(plot.left(), y(level)), pos2(plot.right(), y(level))],
                (1., ink),
                6.,
                4.,
            ) {
                traces.add(seg);
            }
        }
        for (data, color) in [
            (
                overlay.unwrap_or_default(),
                crate::tools::view::trace_color(ui, COMPARE),
            ),
            (curve, accent(ui)),
        ] {
            let points = data
                .iter()
                .enumerate()
                .map(|(i, v)| pos2(x(freq(i as f64 / N as f64)), y(v.read(self.metric))))
                .collect();
            traces.add(egui::Shape::line(points, Stroke::new(2., color)));
        }
        if let Some(pos) = r.interact_pointer_pos() {
            self.cursor = freq(((pos.x - plot.left()) / plot.width()).clamp(0., 1.) as f64);
        }
        let mark = pos2(
            x(self.cursor),
            y(self.model.response(self.cursor).read(self.metric)),
        );
        traces.vline(mark.x, plot.y_range(), (1., ink));
        traces.circle_filled(mark, 4., accent(ui));
        r.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sealed_reference_and_vent_tuning() {
        let mut m = Model {
            vented: false,
            fs: 40.,
            qts: 0.5,
            vas: 50.,
            net: 50.,
            ..Default::default()
        };
        assert!((m.qtc() - 0.5_f64.sqrt()).abs() < 1e-10);
        assert!((m.response(40. * 2_f64.sqrt()).db + 3.0103).abs() < 1e-4);
        assert!((f3(&m.curve()).unwrap() - 56.64).abs() < 0.1);
        assert_eq!(m.response(40.).velocity, 0.);
        m.vented = true;
        m.fb = 40.;
        let le = (m.length() + 0.732 * m.diameter) * 1e-3;
        let fb = SPEED / TAU * (m.area() / (0.05 * le)).sqrt();
        assert!((fb - m.fb).abs() < 1e-6);
        assert!(m.response(fb).excursion < m.response(15.).excursion);
        assert!(m.response(fb).velocity > 0.);
    }
}
