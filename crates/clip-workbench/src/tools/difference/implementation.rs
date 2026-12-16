//! The diagram, document and exported filter share the same coefficient source.
mod code;
use crate::tools::view;
use difference_equation_calc::{
    filter::{BiquadCoeffs, FilterEngine, NonLinearityKind, compute_fir_coeffs},
    ui::filter_designer::FilterDesignerState,
};
use egui::Ui;

#[derive(Default)]
pub(super) struct Export {
    pub open: bool,
    rust: bool,
    bits: u32,
    input_db: Option<f64>,
    preview: Option<(Design, Measurement)>,
}

#[derive(PartialEq)]
struct Design {
    fir: bool,
    coeffs: Vec<f64>,
    bits: u32,
    shift: u32,
    input_db: f64,
}

impl Design {
    fn new(state: &FilterDesignerState, bits: u32, input_db: f64) -> Self {
        let fir = state.engine == FilterEngine::WindowedSincFir;
        let coeffs = if fir {
            compute_fir_coeffs(
                state.filter_type,
                state.fir_taps,
                state.fc,
                state.fir_window,
            )
        } else {
            state
                .cascade()
                .stages
                .iter()
                .flat_map(|c| [c.b0, c.b1, c.b2, c.a1, c.a2])
                .collect()
        };
        let mut shift = 0;
        let scale = (1_i64 << bits) as f64;
        while shift < bits
            && coeffs.iter().any(|c| {
                let k = (c * scale / (1_i64 << shift) as f64).round();
                k >= scale || k < -scale
            })
        {
            shift += 1;
        }
        Self {
            fir,
            coeffs,
            bits,
            shift,
            input_db,
        }
    }
    fn scale(&self) -> i128 {
        1_i128 << self.bits
    }
    fn divisor(&self) -> i128 {
        self.scale() >> self.shift
    }
    fn quantized(&self) -> Vec<i128> {
        self.coeffs
            .iter()
            .map(|c| (c * self.divisor() as f64).round() as i128)
            .collect()
    }
    fn stable(&self, coeffs: &[i128]) -> bool {
        self.fir
            || coeffs.as_chunks::<5>().0.iter().all(|c| {
                let d = self.divisor() as f64;
                let (p, q) = BiquadCoeffs {
                    b0: 0.,
                    b1: 0.,
                    b2: 0.,
                    a1: c[3] as f64 / d,
                    a2: c[4] as f64 / d,
                }
                .poles();
                p.mag().max(q.mag()) < 1.
            })
    }
    fn round(&self, acc: i128, clips: &mut usize) -> i128 {
        let d = self.divisor();
        let sample = acc.signum() * ((acc.abs() + d / 2) / d);
        let limited = sample.clamp(-self.scale(), self.scale() - 1);
        *clips += usize::from(limited != sample);
        limited
    }
    fn measure(&self) -> Measurement {
        let mut clips = 0;
        let mut errors = Vec::with_capacity(2048);
        let coeffs = self.quantized();
        let mut fp = vec![0.; coeffs.len()];
        let mut fixed = vec![0_i128; coeffs.len()];
        let mut energy = 0.;
        let mut seed = 127_u32;
        let level = 10_f64.powf(self.input_db / 20.);
        let scale = self.scale() as f64;
        for _ in 0..2048 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let x = level * (seed as i32 as f64 / 2147483648.);
            let raw = (x * scale).round().clamp(-scale, scale - 1.) as i128;
            let ideal = process(self.fir, &self.coeffs, &mut fp, x, |a| a);
            let actual = process(self.fir, &coeffs, &mut fixed, raw, |a| {
                self.round(a, &mut clips)
            });
            energy += ideal * ideal;
            errors.push(ideal - actual as f64 / scale);
        }
        let power = errors.iter().map(|x| x * x).sum::<f64>();
        Measurement {
            stable: self.stable(&coeffs),
            clips,
            errors,
            rms: (power / 2048.).sqrt(),
            snr: 10. * (energy / power).log10(),
        }
    }
}
fn process<T>(fir: bool, c: &[T], s: &mut [T], mut x: T, mut convert: impl FnMut(T) -> T) -> T
where
    T: Copy
        + std::ops::Mul<Output = T>
        + std::ops::Add<Output = T>
        + std::ops::Sub<Output = T>
        + std::iter::Sum,
{
    if fir {
        s.rotate_right(1);
        s[0] = x;
        return convert(c.iter().zip(s).map(|(&a, b)| a * *b).sum());
    }
    for (b, z) in c.as_chunks::<5>().0.iter().zip(s.as_chunks_mut::<4>().0) {
        let y = convert(b[0] * x + b[1] * z[0] + b[2] * z[1] - b[3] * z[2] - b[4] * z[3]);
        *z = [x, z[0], y, z[2]];
        x = y;
    }
    x
}
struct Measurement {
    stable: bool,
    clips: usize,
    errors: Vec<f64>,
    rms: f64,
    snr: f64,
}
impl Measurement {
    fn show(&self, ui: &mut Ui) {
        if !self.stable {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "Quantized poles reach or exceed unit radius.",
            );
        }
        if !self.rms.is_finite() {
            ui.label("Floating-point response diverged.");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong("Output error");
            ui.monospace(format!("RMS {:.3e} FS", self.rms));
            if self.snr.is_finite() {
                ui.monospace(format!("{:.1} dB signal / error", self.snr));
            }
            if self.clips > 0 {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("{} saturations", self.clips),
                );
            }
        });
        let peak = self
            .errors
            .iter()
            .copied()
            .map(f64::abs)
            .fold(1e-15, f64::max);
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 82.), egui::Sense::hover());
        ui.painter().rect_filled(rect, 4., view::plot_bg(ui));
        let map = |i: usize| {
            egui::pos2(
                rect.left() + rect.width() * i as f32 / 2047.,
                rect.center().y - 38. * (self.errors[i] / peak) as f32,
            )
        };
        ui.painter().add(egui::Shape::line(
            (0..2048).map(map).collect(),
            egui::Stroke::new(1., ui.visuals().hyperlink_color),
        ));
        if let Some(p) = response.hover_pos() {
            let i = ((p.x - rect.left()) / rect.width() * 2047.)
                .round()
                .clamp(0., 2047.) as usize;
            response.on_hover_text(format!("Sample {i}   {:+.4e} FS", self.errors[i]));
        }
        ui.weak(format!(
            "2,048 samples of seeded white noise · floating minus fixed · peak ±{peak:.3e} FS"
        ));
    }
}
impl Export {
    pub fn controls(&mut self, ui: &mut Ui, filter: &FilterDesignerState) {
        if matches!(
            filter.engine,
            FilterEngine::BiquadDirectForm2 | FilterEngine::WindowedSincFir
        ) {
            ui.toggle_value(&mut self.open, "DSP code");
        }
    }
    pub fn show(&mut self, ui: &mut Ui, filter: &FilterDesignerState) {
        let input_db = self.input_db.get_or_insert(-12.);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Back to design").clicked() {
                self.open = false;
            }
            ui.separator();
            ui.selectable_value(&mut self.rust, false, "C");
            ui.selectable_value(&mut self.rust, true, "Rust");
            ui.separator();
            for (bits, label) in [(0, "Float64"), (15, "Q15"), (31, "Q31")] {
                ui.selectable_value(&mut self.bits, bits, label);
            }
            if self.bits != 0 {
                ui.add(
                    egui::Slider::new(input_db, -60.0..=0.)
                        .suffix(" dBFS")
                        .text("Test peak"),
                );
            }
        });
        let d = Design::new(filter, self.bits, *input_db);
        if filter.non_linearity != NonLinearityKind::Clean {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Linear filter only · drive and distortion are excluded.",
            );
        }
        let src = d.source(self.rust);
        ui.horizontal_wrapped(|ui| {
            ui.strong(if d.fir {
                "FIR taps"
            } else {
                "Biquads · b0 b1 b2 a1 a2"
            });
            ui.label(format!("{} Hz", filter.sample_rate));
            view::copy(ui, "Copy code", &src);
            view::copy(ui, "Copy coefficients", &d.list());
        });
        if d.bits != 0 {
            if self.preview.as_ref().is_none_or(|(last, _)| *last != d) {
                let m = d.measure();
                self.preview = Some((d, m));
            }
            if let Some((_, result)) = &self.preview {
                result.show(ui);
            }
        }
        view::code(ui, &src, (ui.clip_rect().height() * 0.60).max(180.));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn precision_and_saturation_follow_export() {
        let state = FilterDesignerState::default();
        let q15 = Design::new(&state, 15, -12.);
        let q31 = Design::new(&state, 31, -12.);
        for d in [&q15, &q31] {
            assert!(
                d.quantized()
                    .iter()
                    .all(|v| (-d.scale()..d.scale()).contains(v))
            );
            let m = d.measure();
            assert!(m.stable && m.snr > 60.);
            let mut clips = 0;
            assert_eq!(d.round(-d.divisor() / 2, &mut clips), -1);
            assert_eq!(d.round(d.scale() * d.divisor(), &mut clips), d.scale() - 1);
            assert_eq!(clips, 1);
        }
        assert!(q31.measure().rms < q15.measure().rms / 1000.);
    }
    #[test]
    fn fir_delay_and_iir_feedback() {
        let mut state = [0.; 4];
        let coeffs = [1., 0., 0., -0.5, 0.];
        assert_eq!(process(false, &coeffs, &mut state, 1., |x| x), 1.);
        assert_eq!(process(false, &coeffs, &mut state, 0., |x| x), 0.5);
        let mut state = [0.; 2];
        assert_eq!(process(true, &[0., 1.], &mut state, 2., |x| x), 0.);
        assert_eq!(process(true, &[0., 1.], &mut state, 0., |x| x), 2.);
    }
    #[test]
    fn generated_filter_variants() {
        for engine in [
            FilterEngine::WindowedSincFir,
            FilterEngine::BiquadDirectForm2,
        ] {
            let state = FilterDesignerState {
                engine,
                pole_count: 6,
                ..Default::default()
            };
            for bits in [0, 15, 31] {
                let design = Design::new(&state, bits, -12.);
                for rust in [true, false] {
                    let src = design.source(rust);
                    assert!(src.contains(&design.list()));
                    assert_eq!(src.contains("scaled by"), bits != 0);
                    assert!(src.contains(if rust {
                        "pub fn filter"
                    } else {
                        "sample_t filter"
                    }));
                }
            }
        }
    }
}
