//! Equal-component second-order sections and one-pole voltage-feedback amplifiers.
use super::{
    Axis, Graph, Scrub, TAU, Ui, adjust, bench, choice, input, preferred, reading, row, unit, warn,
};
use num_complex::Complex64 as C;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Rlc,
    Low,
    High,
    Twin,
    Invert,
    Noninvert,
    Difference,
    Instrument,
    Trigger,
}
use Kind::*;
const MODES: [(Kind, &str); 9] = [
    (Rlc, "Series RLC"),
    (Low, "Sallen–Key LP"),
    (High, "Sallen–Key HP"),
    (Twin, "Twin-T"),
    (Invert, "Inverting"),
    (Noninvert, "Non-inverting"),
    (Difference, "Differential"),
    (Instrument, "Instrumentation"),
    (Trigger, "Schmitt trigger"),
];
pub(super) struct Designer {
    kind: Kind,
    snap: usize,
    r: String,
    series: String,
    c: String,
    l: String,
    rf: String,
    rg: String,
    gbw: String,
    slew: f64,
    peak: f64,
    probe: f64,
    rails: f64,
    reference: f64,
}
impl Default for Designer {
    fn default() -> Self {
        Self {
            kind: Rlc,
            snap: 0,
            r: "10k".into(),
            series: "22".into(),
            c: "10n".into(),
            l: "10m".into(),
            rf: "5k9".into(),
            rg: "10k".into(),
            gbw: "1M".into(),
            slew: 1.,
            peak: 1.,
            probe: 0.,
            rails: 5.,
            reference: 2.5,
        }
    }
}
#[derive(Clone, Copy)]
struct Response {
    kind: Kind,
    f0: f64,
    q: f64,
    k: f64,
    bw: f64,
}
impl Response {
    fn derive(kind: Kind, r: f64, c: f64, l: f64, ratio: f64, gbw: f64) -> Self {
        let f0 = 1. / (TAU * r * c);
        let (k, noise) = match kind {
            Invert => (-ratio, 1. + ratio),
            Difference => (ratio, 1. + ratio),
            Instrument => (1. + 2. * ratio, 1. + 2. * ratio),
            Twin => (ratio / (1. + ratio), 1.),
            Trigger => (ratio, 1.),
            _ => (1. + ratio, 1. + ratio),
        };
        let bw = gbw / noise;
        let (f0, q, k) = match kind {
            Rlc => (1. / (TAU * (l * c).sqrt()), (l / c).sqrt() / r, 1.),
            Low | High => (f0, 1. / (3. - k), k),
            Twin => (f0, 0.25 / (1. - k), k),
            _ => (bw, 0., k),
        };
        Self { kind, f0, q, k, bw }
    }
    fn transfer(self, f: f64) -> C {
        let s = C::I * (f / self.f0);
        let amp = C::ONE / (1. + C::I * (f / self.bw));
        match self.kind {
            Rlc => s / (s + self.q * (1. + s * s)),
            Low | High => {
                let k = self.k * amp;
                let num = if self.kind == High { s * s } else { C::ONE };
                k * num / (1. + s * (3. - k) + s * s)
            }
            Twin => amp * (1. + s * s) / (1. + 4. * s * (1. - self.k * amp) + s * s),
            Instrument => self.k * amp / (1. + C::I * (f / (self.bw * self.k / 2.))),
            _ => self.k * amp,
        }
    }
    fn gain(self, f: f64) -> f64 {
        20. * self.transfer(f).norm().max(1e-6).log10()
    }
    fn phase(self, f: f64) -> f64 {
        self.transfer(f).arg().to_degrees()
    }
    fn bode(self, ui: &mut Ui, h: f32, probe: &mut f64) {
        let color = ui.visuals().hyperlink_color;
        let anchor = self.f0;
        let x = Axis::decades(anchor, 2.5, "Hz");
        let top = match self.kind {
            Rlc | Twin => 1.,
            Low | High => self.k * self.q.max(1.),
            _ => self.k.abs(),
        };
        let ceiling = (20. * top.log10() + 6.).ceil();
        let g = Graph::new(
            ui,
            h * 0.44,
            x,
            Axis::linear(ceiling - 96., ceiling, "dB"),
            Scrub::Horizontal,
        );
        // Include the exact center and a dense sweep within the bandwidth.
        let mut sweep: Vec<_> = (0..=360)
            .map(|i| anchor * 10f64.powf(i as f64 / 72. - 2.5))
            .collect();
        if self.q > 1. {
            sweep.extend((-80..=80).map(|i| anchor * (i as f64 / (40. * self.q)).exp()));
            sweep.sort_by(f64::total_cmp);
        }
        g.line(
            sweep.iter().map(|&f| (f, self.gain(f))),
            egui::Stroke::new(2.5, color),
        );
        ui.strong("Phase");
        let phase = Graph::new(
            ui,
            h * 0.31,
            x,
            Axis::linear(-180., 180., "°"),
            Scrub::Horizontal,
        );
        // Break the line at the principal-value discontinuity.
        let mut path = vec![];
        for f in sweep {
            let a = self.phase(f);
            if let Some(&(_, last)) = path.last()
                && f64::abs(last - a) > 180.
            {
                phase.line(path.drain(..), egui::Stroke::new(2., color));
            }
            path.push((f, a));
        }
        phase.line(path.into_iter(), egui::Stroke::new(2., color));
        if let Some(f) = g.drag.or(phase.drag) {
            *probe = f;
        }
        *probe = probe.clamp(anchor / 316., anchor * 316.);
        let f = g.hover.or(phase.hover).unwrap_or(*probe);
        g.mark(f, self.gain(f), color);
        phase.mark(f, self.phase(f), color);
        for graph in [g, phase] {
            graph.cursor(f, ui.visuals().warn_fg_color);
        }
        ui.monospace(format!(
            "{}     {:.2} dB     {:.1}°",
            unit(f, "Hz"),
            self.gain(f),
            self.phase(f)
        ));
    }
}
fn resistor(ui: &mut Ui, label: &str, text: &mut String, snap: usize) -> Option<f64> {
    let v = input(ui, label, text, "Ω")?;
    let actual = preferred(v, snap);
    if snap != 0 {
        row(ui, "Using", unit(actual, "Ω"));
    }
    Some(actual)
}
impl Designer {
    fn feedback(&mut self, ui: &mut Ui) -> (Option<f64>, Option<f64>) {
        let (rf, rg) = match self.kind {
            Twin => ("Divider lower", "Divider upper"),
            Trigger => ("Reference R", "Feedback R"),
            Instrument => ("Each feedback", "Gain link"),
            Invert | Difference => ("Feedback", "Input"),
            _ => ("Feedback", "To ground"),
        };
        (
            resistor(ui, rf, &mut self.rf, self.snap),
            resistor(ui, rg, &mut self.rg, self.snap),
        )
    }
    fn rlc(&mut self, ui: &mut Ui) -> Option<Response> {
        let r = resistor(ui, "Series R", &mut self.series, self.snap);
        let c = input(ui, "Capacitor", &mut self.c, "F");
        let l = input(ui, "Inductor", &mut self.l, "H");
        ui.weak("Series loop with output measured across R.");
        Some(Response::derive(Rlc, r?, c?, l?, 1., 1.))
    }
    fn parameters(&mut self, ui: &mut Ui) -> Option<Response> {
        choice(ui, &mut self.snap, &["Exact", "E24", "E96"]);
        if self.kind == Rlc {
            return self.rlc(ui);
        }
        let (r, c) = if matches!(self.kind, Low | High | Twin) {
            (
                resistor(ui, "R1 = R2", &mut self.r, self.snap),
                input(ui, "C1 = C2", &mut self.c, "F"),
            )
        } else {
            (Some(1.), Some(1.))
        };
        let (a, b) = self.feedback(ui);
        if self.kind == Trigger {
            adjust(ui, "High rail", &mut self.rails, 0.1..=100., "V");
            adjust(ui, "Reference", &mut self.reference, 0.0..=self.rails, "V");
            return Some(Response::derive(Trigger, 1., 1., 1., a? / b?, 1.));
        }
        if self.kind == Twin
            && let (Some(r), Some(c)) = (r, c)
        {
            row(ui, "R3  ·  parallel pair", unit(r / 2., "Ω"));
            row(ui, "C3  ·  parallel pair", unit(c * 2., "F"));
        }
        ui.separator();
        let gbw = input(ui, "Gain bandwidth", &mut self.gbw, "Hz");
        adjust(ui, "Slew rate", &mut self.slew, 0.001..=10000., "V/µs");
        adjust(ui, "Input peak", &mut self.peak, 0.001..=100., "V");
        Some(Response::derive(self.kind, r?, c?, 1., a? / b?, gbw?))
    }
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (k, label) in MODES {
                if ui.selectable_value(&mut self.kind, k, label).changed() {
                    self.probe = 0.;
                }
            }
        });
        bench(ui, |left, right, h| {
            let Some(resp) = self.parameters(left) else {
                return warn(
                    right,
                    "Enter positive values. SI prefixes such as k, n and µ are supported.",
                );
            };
            if resp.kind == Trigger {
                return self.trigger(right, h, resp.k);
            }
            if resp.q < 0. || !resp.q.is_finite() {
                return warn(
                    right,
                    "Unstable section. Reduce feedback resistance until closed-loop gain is below 3.",
                );
            }
            if self.probe == 0. {
                self.probe = resp.f0;
            }
            if resp.q > 0. {
                reading(left, "Natural frequency", unit(resp.f0, "Hz"));
                row(left, "Ideal Q", format!("{:.3}", resp.q));
                if resp.kind == Rlc {
                    row(left, "−3 dB bandwidth", unit(resp.f0 / resp.q, "Hz"));
                }
            }
            if !matches!(resp.kind, Rlc | Twin) {
                row(left, "Voltage gain", format!("{:.4}×", resp.k));
            }
            right.horizontal_wrapped(|ui| {
                ui.strong("Magnitude");
                ui.weak("Drag either plot to set the probe");
                if ui.button("Center probe").clicked() {
                    self.probe = resp.f0;
                }
            });
            resp.bode(right, h, &mut self.probe);
            if resp.kind != Rlc {
                self.limits(left, right, resp);
            }
        });
    }
    fn limits(&self, left: &mut Ui, right: &mut Ui, resp: Response) {
        let peak = self.peak * resp.transfer(self.probe).norm();
        let required = TAU * peak * self.probe * 1e-6;
        row(left, "Amplifier pole", unit(resp.bw, "Hz"));
        row(left, "Probe peak", unit(peak, "V"));
        row(left, "Slew needed", format!("{required:.4} V/µs"));
        if required > self.slew {
            warn(
                right,
                "Slew limit exceeded at the probe. Reduce amplitude or frequency.",
            );
        }
        right.weak(match self.kind{
            Difference=>"Both input arms use matching resistor ratios. The probe uses differential input voltage.",
            Instrument=>"Two matched input amplifiers and a unity-gain difference stage. The probe uses differential input voltage.",
            Twin=>"Balanced Twin-T with buffered positive feedback. Real notch depth depends on component matching.",
            _=>"Small-signal response with a single amplifier pole. Output rail clipping is excluded.",
        });
    }
    fn trigger(&self, ui: &mut Ui, h: f32, ratio: f64) {
        let lo = self.reference / (1. + ratio);
        let hi = lo + self.rails * ratio / (1. + ratio);
        reading(ui, "Hysteresis", unit(hi - lo, "V"));
        row(ui, "Rising input", unit(hi, "V"));
        row(ui, "Falling input", unit(lo, "V"));
        let v = self.rails;
        ui.strong("Output voltage vs. input voltage");
        let g = Graph::new(
            ui,
            h * 0.56,
            Axis::linear(0., v, "V"),
            Axis::linear(-0.05 * v, 1.05 * v, "V"),
            Scrub::None,
        );
        for (x, ink, label) in [
            (hi, ui.visuals().hyperlink_color, "Rising  →"),
            (lo, ui.visuals().warn_fg_color, "←  Falling"),
        ] {
            g.line(
                [(0., v), (x, v), (x, 0.), (v, 0.)].into_iter(),
                egui::Stroke::new(2., ink),
            );
            ui.colored_label(ink, label);
        }
        ui.weak("Inverting comparator. Positive input tied to reference and output through the two resistors. Low rail is ground.");
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn amplifier_noise_gain_sets_bandwidth_independently_of_sign() {
        let r = Response::derive(Invert, 1., 1., 1., 9., 1e6);
        assert_eq!(r.transfer(0.).re, -9.);
        assert_eq!(r.bw, 100000.);
        assert!((r.transfer(r.bw).norm() - 9. / 2_f64.sqrt()).abs() < 1e-10);
        let instrumentation = Response::derive(Instrument, 1., 1., 1., 5., 1e6);
        assert_eq!(instrumentation.transfer(0.).re, 11.);
        assert_eq!(super::preferred(996., 2), 1000.);
        assert_eq!(super::preferred(469., 1), 470.);
    }
    #[test]
    fn filters_match_center_conditions() {
        for kind in [Low, High] {
            let r = Response::derive(kind, 10000., 1e-8, 1., 0.585786, 1e12);
            assert!((r.transfer(r.f0).norm() / r.k - 0.5_f64.sqrt()).abs() < 1e-5);
        }
        let notch = Response::derive(Twin, 1e4, 1e-8, 1., 9., 1e6);
        assert!(notch.transfer(notch.f0).norm() < 1e-10);
        let rlc = Response::derive(Rlc, 22., 1e-8, 1e-2, 1., 1.);
        assert!(rlc.gain(rlc.f0).abs() < 1e-10);
    }
}
