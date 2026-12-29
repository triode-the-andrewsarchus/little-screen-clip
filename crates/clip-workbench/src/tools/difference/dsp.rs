use super::{Model, linear};
use difference_equation_calc::{
    ast::Equation,
    document::DocumentState,
    sim::{SimulationResult, simulate_with_input},
};
use num_complex::Complex64;
use std::{
    cell::Cell,
    f64::consts::TAU,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, PartialEq)]
pub struct Request {
    pub model: Model,
    pub input: String,
    pub output: String,
    pub wav: Option<Arc<Vec<f64>>>,
    pub precision: Option<Precision>,
    pub sweep: bool,
    pub amplitude: f64,
    pub bin: usize,
}
#[derive(Clone, Copy, PartialEq)]
pub struct Precision {
    pub bits: u32,
    pub frac: u32,
    pub wrap: bool,
    pub truncate: bool,
}
impl Default for Precision {
    fn default() -> Self {
        Self {
            bits: 16,
            frac: 15,
            wrap: false,
            truncate: false,
        }
    }
}
impl Precision {
    fn quantize(self, x: f64, clips: &Cell<usize>) -> f64 {
        let scale = 2f64.powi(self.frac as i32);
        let raw = x * scale;
        let n = if self.truncate {
            raw.trunc()
        } else {
            raw.round()
        };
        let max = 2f64.powi(self.bits as i32 - 1);
        let code = if (-max..max).contains(&n) {
            n
        } else {
            clips.set(clips.get() + 1);
            if self.wrap {
                // Reduce before adding the sign bit. At very large magnitudes
                // even that bit is below the spacing of adjacent f64 values.
                let period = 2. * max;
                let low = if n.is_finite() { n % period } else { 0. };
                (low + max).rem_euclid(period) - max
            } else {
                n.clamp(-max, max - 1.)
            }
        };
        code / scale
    }
}
pub struct Analysis {
    pub clean: Vec<f64>,
    pub processed: Vec<f64>,
    pub clips: usize,
    pub stability: Result<linear::Stability>,
    pub lyapunov: Option<f64>,
    pub response: Vec<Point>,
    pub harmonics: Vec<f64>,
}
pub struct Point {
    pub frequency: f64,
    pub gain: f64,
    pub phase: f64,
    pub delay: Option<f64>,
    pub thd: Option<f64>,
}
fn output(sim: &SimulationResult, name: &str) -> Result<Vec<f64>> {
    if let Some(e) = &sim.failure {
        return Err(format!("{}[{}] · {}", e.variable, e.step, e.message));
    }
    sim.series
        .get(name)
        .map(|s| s.values.clone())
        .ok_or_else(|| "Choose an output".into())
}
impl Request {
    pub fn run(self, cancel: &AtomicBool) -> Result<Analysis> {
        let eqs = self.model.equations()?;
        let s = &self.model.0;
        let params = s.get_parameters_map();
        let clips = Cell::new(0);
        let quant = |v| self.precision.map_or(v, |p| p.quantize(v, &clips));
        let mut report = Analysis {
            clean: vec![],
            processed: vec![],
            clips: 0,
            stability: linear::analyze(&eqs, &params, &self.output, &self.input),
            lyapunov: None,
            response: vec![],
            harmonics: vec![],
        };
        // A tone replaces the input equation and starts at zero state.
        // The waveform generator and its initial conditions can fail independently.
        if self.sweep {
            self.measure(&eqs, &quant, cancel, &mut report)?;
            return Ok(report);
        }
        let input = self
            .wav
            .as_ref()
            .map(|d| (self.input.as_str(), d.as_slice()));
        let n = self.wav.as_ref().map_or(s.sample_count, |d| d.len());
        if n * eqs.len() > 4_194_304 {
            return Err("Shorten the WAV or reduce the number of equations.".into());
        }
        let result = self.simulate(&eqs, n, input, &|x| x)?;
        report.clean = output(&result, &self.output)?;
        report.processed = if self.precision.is_some() {
            // Keep the stimulus generator and its sample index at full precision.
            let input = input.or_else(|| self.stimulus(&result, &eqs));
            output(&self.simulate(&eqs, n, input, &quant)?, &self.output)?
        } else {
            report.clean.clone()
        };
        report.clips = clips.get();
        if input.is_none() {
            report.lyapunov = eqs
                .iter()
                .find(|e| e.target_var == self.output)
                .and_then(|e| linear::lyapunov(e, &params, &result));
        }
        Ok(report)
    }
    fn stimulus<'a>(
        &self,
        result: &'a SimulationResult,
        eqs: &[Equation],
    ) -> Option<(&'static str, &'a [f64])> {
        let source = eqs.iter().find(|e| e.target_var == "x")?;
        let deps =
            difference_equation_calc::deps::analyze_dependencies(std::slice::from_ref(source))
                .ok()?;
        if self.input == "x"
            && self.input != self.output
            && deps.referenced_parameters.contains("n")
        {
            return Some(("x", result.series.get("x")?.values.as_slice()));
        }
        None
    }
    fn simulate(
        &self,
        eqs: &[Equation],
        n: usize,
        input: Option<(&str, &[f64])>,
        quant: &dyn Fn(f64) -> f64,
    ) -> Result<SimulationResult> {
        let s = &self.model.0;
        simulate_with_input(
            eqs,
            &s.initial_conditions,
            &s.get_parameters_map(),
            n,
            input,
            quant,
        )
        .map_err(|e| format!("{e:?}"))
    }
    fn measure(
        &self,
        eqs: &[Equation],
        quant: &dyn Fn(f64) -> f64,
        cancel: &AtomicBool,
        report: &mut Analysis,
    ) -> Result<()> {
        let s = &self.model.0;
        if self.input == self.output {
            return Err("Choose distinct input and output signals for the sweep.".into());
        }
        let mut bins = (1..=127).map(|k| k * 4).collect::<Vec<_>>();
        bins.push(self.bin);
        bins.sort_unstable();
        bins.dedup();
        let mut planner = rustfft::FftPlanner::new();
        let fft = planner.plan_fft_forward(N);
        for k in bins {
            if cancel.load(Ordering::Relaxed) {
                return Err("Sweep cancelled".into());
            }
            let mut y = tone(s, eqs, &self.input, &self.output, self.amplitude, k, quant)?;
            fft.process(&mut y);
            let harmonics: Vec<_> = (1..=(N / 2 - 1) / k)
                .map(|j| 2. * y[j * k].norm() / N as f64)
                .collect();
            let fundamental = harmonics[0];
            let thd = (fundamental > 1e-12 && harmonics.len() > 1).then(|| {
                100. * harmonics[1..].iter().map(|m| m * m).sum::<f64>().sqrt() / fundamental
            });
            if k == self.bin {
                report.harmonics = harmonics;
            }
            let mut phase = (y[k] * Complex64::i()).arg();
            let frequency = k as f64 / N as f64;
            let delay = report.response.last().and_then(|prev| {
                let delta = (phase - prev.phase + TAU / 2.).rem_euclid(TAU) - TAU / 2.;
                phase = prev.phase + delta;
                (fundamental > 1e-10 && prev.gain > -180.)
                    .then_some(-delta / (TAU * (frequency - prev.frequency)))
            });
            report.response.push(Point {
                frequency,
                gain: 20. * (fundamental / self.amplitude).max(1e-12).log10(),
                phase,
                delay,
                thd,
            });
        }
        Ok(())
    }
}
pub const N: usize = 1024;
fn tone(
    s: &DocumentState,
    eqs: &[Equation],
    input: &str,
    out: &str,
    amp: f64,
    k: usize,
    q: &dyn Fn(f64) -> f64,
) -> Result<Vec<Complex64>> {
    let signal: Vec<_> = (0..3 * N)
        .map(|i| amp * (TAU * k as f64 * i as f64 / N as f64).sin())
        .collect();
    let sim = simulate_with_input(
        eqs,
        &Default::default(),
        &s.get_parameters_map(),
        signal.len(),
        Some((input, &signal)),
        q,
    )
    .map_err(|e| format!("{e:?}"))?;
    Ok(output(&sim, out)?[2 * N..]
        .iter()
        .map(|&v| Complex64::new(v, 0.))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use difference_equation_calc::document::EquationDoc;
    fn request(eq: &str) -> Request {
        let equations = ["x[n+1] = 0", eq]
            .iter()
            .enumerate()
            .map(|(i, s)| EquationDoc {
                id: i as u64 + 1,
                source: s.to_string(),
                color_idx: i,
            })
            .collect();
        let state = DocumentState {
            equations,
            initial_conditions: Default::default(),
            parameters: Vec::new(),
            sample_count: 4096,
            ..Default::default()
        };
        Request {
            model: Model::new(&state, false),
            input: "x".into(),
            output: "y".into(),
            wav: None,
            precision: None,
            sweep: false,
            amplitude: 0.5,
            bin: 16,
        }
    }
    #[test]
    fn measured_delay() {
        let mut r = request("y[n+1] = x[n]");
        r.sweep = true;
        let a = r.run(&AtomicBool::new(false)).unwrap();
        for point in &a.response[1..] {
            assert!(point.gain.abs() < 1e-8);
            assert!((point.delay.unwrap() - 1.).abs() < 1e-7);
            assert!((point.phase + TAU * point.frequency).abs() < 1e-8);
            if let Some(thd) = point.thd {
                assert!(thd < 1e-7);
            }
        }
    }
    #[test]
    fn tone_replaces_the_waveform_generator() {
        let mut r = request("y[n+1] = x[n+1]");
        r.model.0.equations[0].source = "x[n+1] = 1 / n".into();
        let cancel = AtomicBool::new(false);
        assert!(r.clone().run(&cancel).is_err());
        r.sweep = true;
        let a = r.run(&cancel).unwrap();
        assert!((a.harmonics[0] - 0.5).abs() < 1e-10);
    }
    #[test]
    fn cancelled_terms_do_not_add_spurious_poles_or_zeros() {
        let r = request("y[n+1] = x[n+1] + y[n] - y[n]");
        let a = r.run(&AtomicBool::new(false)).unwrap();
        let s = a.stability.unwrap();
        assert!(s.poles.is_empty() && s.zeros.is_empty());
    }
    #[test]
    fn feedback_poles_and_file_drive() {
        let mut r = request("y[n+1] = 0.5 * y[n] + x[n+1] - 0.25 * x[n]");
        r.wav = Some(Arc::new(vec![0., 1., 0., 0.]));
        let a = r.run(&AtomicBool::new(false)).unwrap();
        assert_eq!(a.clean, [0., 1., 0.25, 0.125]);
        let s = a.stability.unwrap();
        assert_eq!(s.margin, 0.5);
        assert_eq!(s.zeros, [Complex64::new(0.25, 0.)]);
    }
    #[test]
    fn logistic_exponent() {
        let mut r = request("y[n+1] = 4 * y[n] * (1 - y[n])");
        r.model.0.initial_conditions.insert("y".into(), 0.12345);
        let a = r.run(&AtomicBool::new(false)).unwrap();
        assert!((a.lyapunov.unwrap() - 2f64.ln()).abs() < 0.01);
        assert!(a.stability.is_err());
    }
    #[test]
    fn fixed_arithmetic() {
        let mut q = Precision::default();
        let count = Cell::new(0);
        assert_eq!(q.quantize(1., &count), 32767. / 32768.);
        q.wrap = true;
        assert_eq!(q.quantize(1., &count), -1.);
        assert_eq!(count.get(), 2);
        // The scaled integer can be much larger than the f64 significand.
        for x in [2_f64.powi(55), -2_f64.powi(55), f64::MAX] {
            assert_eq!(q.quantize(x, &count), 0.);
        }
        let mut r = request("y[n+1] = x[n+1] + x[n+1]");
        r.precision = Some(q);
        r.wav = Some(Arc::new(vec![0., 0.75, 0.]));
        let a = r.run(&AtomicBool::new(false)).unwrap();
        assert_eq!(a.processed[1], -0.5);
        assert_eq!(a.clean[1], 1.5);
    }
}
