//! Quasi-static transmission lines, DC conductors and steady-state thermal paths.
use super::{Axis, Graph, Scrub, Ui, adjust, bench, choice, reading, row, unit, warn};
use std::f64::consts::PI;
pub(super) struct Power {
    mode: usize,
    solve: usize,
    current: f64,
    width: f64,
    rise: f64,
    oz: usize,
    board: f64,
    length: f64,
    distance: f64,
    temp: f64,
    gap: f64,
    er: f64,
    target: f64,
    awg: f64,
    supply: f64,
    losses: f64,
    rjc: f64,
    rcs: f64,
    rsa: f64,
    max_t: f64,
}
impl Default for Power {
    fn default() -> Self {
        Self {
            mode: 0,
            solve: 0,
            current: 2.,
            width: 1.,
            rise: 10.,
            oz: 1,
            board: 1.6,
            length: 50.,
            distance: 5.,
            temp: 25.,
            gap: 0.2,
            er: 4.3,
            target: 50.,
            awg: 18.,
            supply: 12.,
            losses: 5.,
            rjc: 2.,
            rcs: 0.5,
            rsa: 8.,
            max_t: 125.,
        }
    }
}
// Brooks/Adam external copper fit. mils and a board correction for 0.25 W/(m K).
fn thermal_factor(board: f64, oz: f64) -> f64 {
    let area = 24.93 * (board / 0.0254).powf(-0.755) * 0.991;
    215.3 * area.powf(1.15) / (oz * 35. / 25.4)
}
fn rise(factor: f64, amps: f64, w: f64) -> f64 {
    factor * amps.powi(2) / (w / 0.0254).powf(1.15)
}
fn resistance(length_m: f64, area_mm2: f64, temp: f64) -> f64 {
    0.01724 * (1. + 0.00393 * (temp - 20.)) * length_m / area_mm2
}
fn microstrip(u: f64, er: f64) -> (f64, f64) {
    let correction = 0.04 * (1. - u).max(0.).powi(2);
    let eff = 0.5 * (er + 1. + (er - 1.) * ((1. + 12. / u).sqrt().recip() + correction));
    let z = if u <= 1. {
        60. * (8. / u + u / 4.).ln()
    } else {
        120. * PI / (u + 1.393 + 0.667 * (u + 1.444).ln())
    };
    (z / eff.sqrt(), eff)
}
// Complete elliptic integral ratio K(k)/K(k'), via the arithmetic-geometric mean.
fn elliptic_ratio(k: f64) -> f64 {
    let agm = |mut b: f64| {
        let mut a = 1.;
        for _ in 0..18 {
            (a, b) = ((a + b) * 0.5, (a * b).sqrt());
        }
        a
    };
    agm(k) / agm((1. - k * k).max(0.).sqrt())
}
fn cpw(w: f64, gap: f64, h: f64, er: f64) -> (f64, f64) {
    let ratio = elliptic_ratio(w / (w + 2. * gap));
    let a = PI * w / (4. * h);
    let b = PI * (w + 2. * gap) / (4. * h);
    // sinh(a)/sinh(b) in a form that stays bounded on very thin substrates.
    let k = (a - b).exp() * (-2. * a).exp_m1() / (-2. * b).exp_m1();
    let eff = 1. + 0.5 * (er - 1.) * elliptic_ratio(k) / ratio;
    (30. * PI / (eff.sqrt() * ratio), eff)
}
impl Power {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        choice(
            ui,
            &mut self.mode,
            &[
                "Trace current",
                "Microstrip",
                "Coplanar waveguide",
                "Wire drop",
                "Heatsink",
            ],
        );
        bench(ui, |left, right, h| match self.mode {
            0 => self.trace(left, right, h),
            1 | 2 => self.line(left, right, h),
            3 => self.wire(left, right, h),
            _ => self.heat(left, right, h),
        });
    }
    fn trace(&mut self, l: &mut Ui, r: &mut Ui, h: f32) {
        l.strong("Solve for");
        choice(l, &mut self.solve, &["Width", "Current", "Rise"]);
        l.separator();
        l.label("Copper weight · oz/ft²");
        choice(l, &mut self.oz, &["½", "1", "2", "3"]);
        let oz = [0.5, 1., 2., 3.][self.oz];
        adjust(l, "Board thickness", &mut self.board, 0.3..=3.2, "mm");
        if self.solve != 0 {
            adjust(l, "Trace width", &mut self.width, 0.01..=100., "mm");
        }
        if self.solve != 1 {
            adjust(l, "Current", &mut self.current, 0.01..=100., "A");
        }
        if self.solve != 2 {
            adjust(l, "Temperature rise", &mut self.rise, 1.0..=100., "°C");
        }
        adjust(l, "Length", &mut self.length, 1.0..=10000., "mm");
        adjust(l, "Ambient", &mut self.temp, -50.0..=150., "°C");
        let factor = thermal_factor(self.board, oz);
        let (mut w, mut i, mut dt) = (self.width, self.current, self.rise);
        match self.solve {
            0 => w = 0.0254 * (factor * i * i / dt).powf(1. / 1.15),
            1 => i = (dt / rise(factor, 1., w)).sqrt(),
            _ => dt = rise(factor, i, w),
        }
        let (label, value) = [
            ("Width", format!("{w:.3} mm")),
            ("Current", unit(i, "A")),
            ("Temperature rise", format!("{dt:.2} °C")),
        ][self.solve]
            .clone();
        reading(r, label, value);
        let resistance = resistance(self.length / 1000., w * 0.035 * oz, self.temp + dt);
        row(l, "DC resistance", unit(resistance, "Ω"));
        row(l, "Voltage drop", unit(i * resistance, "V"));
        row(l, "Copper loss", unit(i * i * resistance, "W"));
        r.strong("Temperature rise vs. current");
        let plot = Graph::new(
            r,
            h * 0.56,
            Axis::linear(0., i * 1.5, "A"),
            Axis::linear(0., dt * 2.4, "°C"),
            Scrub::None,
        );
        plot.trace(r.visuals().hyperlink_color, |a| rise(factor, a, w));
        plot.mark(i, dt, r.visuals().warn_fg_color);
        {
            let a = plot.hover.unwrap_or(i);
            r.monospace(format!("{}   +{:.1} °C", unit(a, "A"), rise(factor, a, w)));
        }
        r.weak("IPC-2152 outer-layer curve fit · isolated trace, still air, 0.25 W/(m·K) laminate, no nearby planes. Verify on the actual stackup.");
        if oz < 2. || dt > 100. {
            warn(
                r,
                "Extrapolated outside published copper weights or temperature range.",
            );
        }
    }
    fn impedance(&self, w: f64) -> (f64, f64) {
        if self.mode == 1 {
            microstrip(w / self.board, self.er)
        } else {
            cpw(w, self.gap, self.board, self.er)
        }
    }
    fn match_width(&self) -> Option<f64> {
        let (mut lo, mut hi) = (0.01, 100.);
        if self.impedance(lo).0 < self.target || self.impedance(hi).0 > self.target {
            return None;
        }
        for _ in 0..60 {
            let mid = (lo + hi) / 2.;
            if self.impedance(mid).0 > self.target {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Some(hi)
    }
    fn line(&mut self, l: &mut Ui, r: &mut Ui, h: f32) {
        let cpw = self.mode == 2;
        l.strong("Stackup");
        adjust(l, "Dielectric height", &mut self.board, 0.05..=5., "mm");
        adjust(l, "Relative ε", &mut self.er, 1.0..=15., "");
        if cpw {
            adjust(l, "Gap per side", &mut self.gap, 0.01..=10., "mm");
        }
        adjust(l, "Trace width", &mut self.width, 0.01..=100., "mm");
        l.separator();
        adjust(l, "Target Z₀", &mut self.target, 5.0..=300., "Ω");
        if let Some(width) = self.match_width() {
            if l.button(format!("Set width to {width:.4} mm")).clicked() {
                self.width = width;
            }
        } else {
            warn(l, "Target outside the 0.01–100 mm width range.");
        }
        let (z, eff) = self.impedance(self.width);
        reading(r, "Characteristic impedance", format!("{z:.2} Ω"));
        row(l, "Effective ε", format!("{eff:.3}"));
        row(l, "Delay per cm", unit(0.01 * eff.sqrt() / 299792458., "s"));
        self.cross_section(r, h * 0.27);
        r.strong("Impedance vs. width · drag to set width");
        let graph = Graph::new(
            r,
            h * 0.39,
            Axis::decades(1., 2., "mm"),
            Axis::linear(0., self.impedance(0.01).0 * 1.06, "Ω"),
            Scrub::Horizontal,
        );
        graph.trace(r.visuals().hyperlink_color, |w| self.impedance(w).0);
        graph.mark(self.width, z, r.visuals().warn_fg_color);
        if let Some(w) = graph.drag {
            self.width = w.clamp(0.01, 100.);
        }
        r.weak("Quasi-static thin conductor model. No solder mask or metal thickness correction.");
    }
    fn cross_section(&self, ui: &mut Ui, h: f32) {
        use egui::{Align2, Color32, FontId, Rect, pos2, vec2};
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::hover());
        let p = ui.painter_at(r);
        p.rect_filled(r, 6., super::view::plot_bg(ui));
        let half = (r.width() * 0.3 * self.width as f32
            / (self.width
                + if self.mode == 2 {
                    2. * self.gap
                } else {
                    self.board
                }) as f32)
            .max(1.);
        let x = r.center().x;
        let y = r.top() + h * 0.34;
        let layer = |a, b, y, c| {
            p.rect_filled(Rect::from_min_max(pos2(a, y - 8.), pos2(b, y)), 1., c);
        };
        let copper = Color32::from_rgb(220, 145, 78);
        p.rect_filled(
            Rect::from_min_max(pos2(r.left(), y), r.right_bottom() - vec2(0., 12.)),
            0.,
            ui.visuals().hyperlink_color.gamma_multiply(0.18),
        );
        layer(x - half, x + half, y, copper);
        if self.mode == 2 {
            layer(r.left(), x - r.width() * 0.3, y, copper);
            layer(x + r.width() * 0.3, r.right(), y, copper);
        } else {
            layer(r.left(), r.right(), r.bottom() - 4., copper);
        }
        for (at, t) in [
            (y - 21., format!("Signal  {:.3} mm", self.width)),
            (
                y + 0.25 * h,
                format!(
                    "Dielectric  {:.3} mm   ·   {}",
                    self.board,
                    if self.mode == 2 {
                        "unbacked"
                    } else {
                        "ground plane below"
                    }
                ),
            ),
        ] {
            p.text(
                pos2(x, at),
                Align2::CENTER_CENTER,
                t,
                FontId::proportional(14.),
                ui.visuals().text_color(),
            );
        }
    }
    fn wire(&mut self, l: &mut Ui, r: &mut Ui, h: f32) {
        l.strong("Copper pair");
        l.add(
            egui::Slider::new(&mut self.awg, 0.0..=40.)
                .integer()
                .suffix(" AWG"),
        );
        adjust(l, "One-way length", &mut self.distance, 0.1..=10000., "m");
        adjust(l, "Load current", &mut self.current, 0.01..=100., "A");
        adjust(l, "Supply", &mut self.supply, 0.01..=1000., "V");
        adjust(l, "Conductor temp.", &mut self.temp, -50.0..=150., "°C");
        let dia = 0.127 * 92_f64.powf((36. - self.awg) / 39.);
        let area = PI * dia * dia / 4.;
        let ohm = resistance(2. * self.distance, area, self.temp);
        let drop = ohm * self.current;
        reading(
            r,
            "Loop drop",
            format!("{}  ·  {:.2}%", unit(drop, "V"), 100. * drop / self.supply),
        );
        row(l, "Bare diameter", format!("{dia:.3} mm"));
        row(l, "Cross section", format!("{area:.4} mm²"));
        row(l, "Loop resistance", unit(ohm, "Ω"));
        row(l, "Loss", unit(drop * self.current, "W"));
        if drop >= self.supply {
            warn(r, "The source cannot sustain this current over this cable.");
        }
        r.strong("Voltage across load vs. one-way distance");
        let g = Graph::new(
            r,
            h * 0.65,
            Axis::linear(0., self.distance * 1.4, "m"),
            Axis::linear(0., self.supply, "V"),
            Scrub::Horizontal,
        );
        g.trace(r.visuals().hyperlink_color, |x| {
            self.supply - drop * x / self.distance
        });
        g.mark(self.distance, self.supply - drop, r.visuals().warn_fg_color);
        if let Some(x) = g.drag {
            self.distance = x.clamp(0.1, 10000.);
        }
        r.weak("Includes the return conductor. The calculation excludes termination resistance and ampacity limits.");
    }
    fn heat(&mut self, l: &mut Ui, r: &mut Ui, h: f32) {
        l.strong("Thermal path");
        adjust(l, "Dissipation", &mut self.losses, 0.001..=1000., "W");
        adjust(l, "Ambient", &mut self.temp, -50.0..=150., "°C");
        adjust(l, "Junction limit", &mut self.max_t, 1.0..=250., "°C");
        adjust(l, "Junction → case", &mut self.rjc, 0.0..=100., "K/W");
        adjust(l, "Case → sink", &mut self.rcs, 0.0..=100., "K/W");
        adjust(l, "Sink → air", &mut self.rsa, 0.01..=200., "K/W");
        let total = self.rjc + self.rcs + self.rsa;
        let junction = self.temp + self.losses * total;
        let max = (self.max_t - self.temp) / self.losses - self.rjc - self.rcs;
        reading(r, "Junction", format!("{junction:.1} °C"));
        if max <= 0. {
            warn(l, "Even an ideal heatsink exceeds this thermal budget.");
        } else {
            row(l, "Max sink → air", format!("{max:.2} K/W"));
        }
        row(
            l,
            "Sink",
            format!("{:.1} °C", self.temp + self.losses * self.rsa),
        );
        row(
            l,
            "Case",
            format!("{:.1} °C", junction - self.losses * self.rjc),
        );
        if junction > self.max_t {
            warn(
                r,
                "Junction limit exceeded. Reduce power or thermal resistance.",
            );
        }
        r.strong("Junction temperature vs. dissipation");
        let max_p = ((self.max_t - self.temp) / total).max(self.losses) * 1.2;
        let g = Graph::new(
            r,
            h * 0.65,
            Axis::linear(0., max_p, "W"),
            Axis::linear(self.temp.min(self.max_t), self.temp + total * max_p, "°C"),
            Scrub::Horizontal,
        );
        g.trace(r.visuals().hyperlink_color, |p| self.temp + total * p);
        g.dashed(
            [(0., self.max_t), (max_p, self.max_t)],
            egui::Stroke::new(1.5, r.visuals().warn_fg_color),
        );
        g.mark(self.losses, junction, r.visuals().hyperlink_color);
        if let Some(p) = g.drag {
            self.losses = p.clamp(0.001, 1000.);
        }
        r.weak("Steady state · one heat source and one series thermal path.");
    }
}
#[test]
fn board_fit_and_rf_solutions() {
    let k = thermal_factor(1.6, 1.);
    assert!((rise(k, 2., 1.) - 10.).abs() < 0.1);
    for mode in [1, 2] {
        let p = Power {
            mode,
            ..Default::default()
        };
        let width = p.match_width().unwrap();
        assert!((p.impedance(width).0 - 50.).abs() < 1e-6);
    }
    assert!((resistance(1., 1., 20.) - 0.01724).abs() < 1e-8);
}
