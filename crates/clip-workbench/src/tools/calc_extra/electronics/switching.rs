//! Timing and energy storage for ideal astables and continuous-mode converters.
use super::{
    Axis, Graph, Scrub, Ui, adjust, bench, choice, input, preferred, reading, row, unit, warn,
};
use std::f64::consts::LN_2;

pub(super) struct Switching {
    mode: usize,
    frequency: f64,
    duty: f64,
    cap: String,
    snap: usize,
    vin: f64,
    outputs: [f64; 2],
    load: f64,
    fs: f64,
    coil: String,
    ripple: f64,
}
impl Default for Switching {
    fn default() -> Self {
        Self {
            mode: 0,
            frequency: 1000.,
            duty: 65.,
            cap: "10n".into(),
            snap: 0,
            vin: 12.,
            outputs: [5., 24.],
            load: 1.,
            fs: 250.,
            coil: "47u".into(),
            ripple: 25.,
        }
    }
}
struct Timing {
    a: f64,
    b: f64,
    high: f64,
    low: f64,
}
impl Timing {
    fn new(f: f64, d: f64, c: f64, snap: usize) -> Self {
        let total = 1. / (LN_2 * c * f);
        let a = preferred(total * (2. * d - 1.), snap);
        let b = preferred(total * (1. - d), snap);
        Self {
            a,
            b,
            high: LN_2 * (a + b) * c,
            low: LN_2 * b * c,
        }
    }
    fn cap(&self, time: f64) -> f64 {
        if time < self.high {
            1. - 2. / 3. * (-LN_2 * time / self.high).exp()
        } else {
            2. / 3. * (-LN_2 * (time - self.high) / self.low).exp()
        }
    }
}
struct Converter {
    d: f64,
    avg: f64,
    delta: f64,
    cap: f64,
}
impl Converter {
    fn new(vin: f64, out: f64, load: f64, f: f64, l: f64, vpp: f64) -> Self {
        let boost = out > vin;
        let d = if boost { 1. - vin / out } else { out / vin };
        let avg = if boost { load / (1. - d) } else { load };
        let delta = if boost { vin } else { vin - out } * d / (f * l);
        let cap = if boost {
            load * d / (f * vpp)
        } else {
            delta / (8. * f * vpp)
        };
        Self { d, avg, delta, cap }
    }
}
impl Switching {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        choice(ui, &mut self.mode, &["555 astable", "Buck", "Boost"]);
        bench(ui, |left, right, h| {
            if self.mode == 0 {
                self.timer(left, right, h)
            } else {
                self.converter(left, right, h)
            }
        });
    }
    fn timer(&mut self, l: &mut Ui, r: &mut Ui, h: f32) {
        l.strong("Target frequency");
        l.spacing_mut().slider_width = (l.available_width() - 144.).max(80.);
        l.add(
            egui::Slider::new(&mut self.frequency, 1.0..=100000.)
                .logarithmic(true)
                .suffix(" Hz"),
        );
        l.label("High duty cycle");
        l.add(egui::Slider::new(&mut self.duty, 50.1..=99.9).suffix("%"));
        let cap = input(l, "Timing capacitor", &mut self.cap, "F");
        choice(l, &mut self.snap, &["Exact", "E24", "E96"]);
        l.weak(
            "Standard two-resistor astable. R1 charges from VCC. R2 also sets the discharge time.",
        );
        let Some(c) = cap else {
            return warn(r, "Enter a positive capacitance.");
        };
        let t = Timing::new(self.frequency, self.duty / 100., c, self.snap);
        let period = t.high + t.low;
        l.separator();
        row(l, "R1", unit(t.a, "Ω"));
        row(l, "R2", unit(t.b, "Ω"));
        row(l, "High time", unit(t.high, "s"));
        row(l, "Low time", unit(t.low, "s"));
        if t.a < 1000. || t.b < 1000. || t.a + t.b > 10e6 {
            warn(
                l,
                "Check the discharge current and input leakage limits for these resistor values.",
            );
        }
        reading(
            r,
            "Achieved",
            format!(
                "{}   ·   {:.2}% high",
                unit(1. / period, "Hz"),
                100. * t.high / period
            ),
        );
        let ink = r.visuals().hyperlink_color;
        let accent = r.visuals().warn_fg_color;
        r.horizontal_wrapped(|ui| {
            ui.colored_label(ink, "Output");
            ui.colored_label(accent, "Capacitor");
            ui.weak("Voltage as a fraction of VCC");
        });
        let g = Graph::new(
            r,
            h * 0.64,
            Axis::linear(0., 2. * period, "s"),
            Axis::linear(0., 1., ""),
            Scrub::None,
        );
        g.trace(accent, |x| t.cap(x % period));
        g.line(
            (0..2).flat_map(|i| {
                let x = period * i as f64;
                [
                    (x, 1.),
                    (x + t.high, 1.),
                    (x + t.high, 0.),
                    (x + period, 0.),
                ]
            }),
            egui::Stroke::new(2., ink),
        );
        for y in [1. / 3., 2. / 3.] {
            g.dashed(
                [(0., y), (period * 2., y)],
                egui::Stroke::new(1., r.visuals().weak_text_color()),
            );
        }
        if let Some(x) = g.hover {
            r.monospace(format!(
                "{}    {:.3} × VCC",
                unit(x, "s"),
                t.cap(x % period)
            ));
        } else {
            r.weak("The capacitor charges from ⅓ to ⅔ of VCC, then discharges through R2.");
        }
    }
    fn converter(&mut self, l: &mut Ui, r: &mut Ui, h: f32) {
        let boost = self.mode == 2;
        l.strong("Power stage");
        adjust(l, "Input", &mut self.vin, 0.1..=200., "V");
        let out = &mut self.outputs[self.mode - 1];
        adjust(l, "Output", out, 0.1..=200., "V");
        adjust(l, "Load", &mut self.load, 0.001..=100., "A");
        adjust(l, "Switching", &mut self.fs, 1.0..=10000., "kHz");
        let coil = input(l, "Inductance", &mut self.coil, "H");
        adjust(l, "Max ripple", &mut self.ripple, 0.1..=1000., "mV pp");
        let Some(coil) = coil else {
            return warn(r, "Enter a positive inductance.");
        };
        if (boost && *out <= self.vin) || (!boost && *out >= self.vin) {
            return warn(
                r,
                if boost {
                    "Boost requires output above input."
                } else {
                    "Buck requires output below input."
                },
            );
        }
        let freq = self.fs * 1e3;
        let c = Converter::new(self.vin, *out, self.load, freq, coil, self.ripple * 1e-3);
        reading(r, "Duty cycle", format!("{:.2}%", c.d * 100.));
        row(l, "Average coil", unit(c.avg, "A"));
        row(l, "Coil ripple p-p", unit(c.delta, "A"));
        row(l, "Peak coil", unit(c.avg + c.delta / 2., "A"));
        row(l, "Boundary L", unit(coil * c.delta / (2. * c.avg), "H"));
        if c.avg < c.delta / 2. {
            warn(
                r,
                "Below continuous conduction. Increase inductance above boundary L to use this model.",
            );
            return;
        }
        reading(l, "Min C out", unit(c.cap, "F"));
        r.strong("Inductor current over two switching periods");
        let g = Graph::new(
            r,
            h * 0.61,
            Axis::linear(0., 2. / freq, "s"),
            Axis::linear(
                (c.avg - c.delta * 0.8).min(c.avg * 0.8),
                c.avg + c.delta * 0.8,
                "A",
            ),
            Scrub::None,
        );
        let points = (0..2).flat_map(|i| {
            let x = i as f64;
            [
                (x / freq, c.avg - c.delta * 0.5),
                ((x + c.d) / freq, c.avg + c.delta * 0.5),
                ((x + 1.) / freq, c.avg - c.delta * 0.5),
            ]
        });
        g.line(points, egui::Stroke::new(2.5, r.visuals().hyperlink_color));
        g.dashed(
            [(0., c.avg), (2. / freq, c.avg)],
            egui::Stroke::new(1., r.visuals().warn_fg_color),
        );
        r.weak("Ideal continuous conduction. Minimum capacitance covers switching ripple only. Allow extra margin for ESR, DC bias and load transients.");
    }
}
#[test]
fn timer_and_power_stage_examples() {
    let t = Timing::new(1000., 0.6, 1e-8, 0);
    assert!((t.high - 0.0006).abs() < 1e-12);
    assert!((t.cap(t.high) - 2. / 3.).abs() < 1e-9);
    let buck = Converter::new(10., 5., 2., 100e3, 100e-6, 0.025);
    assert!((buck.delta - 0.25).abs() < 1e-9);
    assert!((buck.cap - 12.5e-6).abs() < 1e-10);
    let boost = Converter::new(5., 10., 1., 100e3, 100e-6, 0.025);
    assert!((boost.avg - 2.).abs() < 1e-9);
    assert!((boost.cap - 200e-6).abs() < 1e-10);
}
