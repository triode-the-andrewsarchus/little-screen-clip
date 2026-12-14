//! Noise uses the same digital section as the engineering plots. The callback
//! changes stages without allocating, locking, or clearing the noise source.
use little_clip_core::engineering::analysis::{Biquad, FilterKind, FilterStage};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub const FILTERS: [(Option<FilterKind>, &str); 4] = [
    (None, "No filter"),
    (Some(FilterKind::LowPass), "Low-pass"),
    (Some(FilterKind::HighPass), "High-pass"),
    (Some(FilterKind::BandPass), "Band-pass"),
];
pub const COLORS: [&str; 3] = ["White", "Pink", "Brown"];

#[derive(Clone, Copy)]
pub struct Noise {
    pub color: usize,
    pub mode: usize,
    pub hz: f32,
    pub q: f32,
}
impl Default for Noise {
    fn default() -> Self {
        Self {
            color: 0,
            mode: 0,
            hz: 1000.,
            q: std::f32::consts::FRAC_1_SQRT_2,
        }
    }
}
impl Noise {
    pub fn stage(self) -> Option<FilterStage> {
        let kind = FILTERS.get(self.mode)?.0?;
        Some(FilterStage {
            kind,
            frequency_hz: self.hz.into(),
            q: self.q.into(),
        })
    }
}

#[derive(Default)]
pub struct Parameters {
    mode: AtomicU32,
    hz: AtomicU32,
    q: AtomicU32,
}
impl Parameters {
    pub fn publish(&self, s: Noise) {
        self.hz.store(s.hz.to_bits(), Relaxed);
        self.q.store(s.q.to_bits(), Relaxed);
        self.mode.store(s.mode as u32, Relaxed);
    }
    pub fn stage(&self) -> Option<FilterStage> {
        Noise {
            color: 0,
            mode: self.mode.load(Relaxed) as usize,
            hz: super::value(&self.hz),
            q: super::value(&self.q),
        }
        .stage()
    }
}

#[derive(Default)]
pub struct LiveFilter {
    started: bool,
    target: Option<FilterStage>,
    active: Option<Biquad>,
    previous: Option<Biquad>,
    left: u32,
    total: u32,
}

impl LiveFilter {
    /// A new filter starts cold. Overlap its first 6 ms with the last samples
    /// of the previous filter, then accept the newest requested coefficients.
    pub fn set(&mut self, stage: Option<FilterStage>, rate: u32) {
        if self.left > 0 || (self.started && self.target == stage) {
            return;
        }
        self.target = stage;
        let section = stage.and_then(|s| Biquad::new(&s, rate.into()).ok());
        self.previous = std::mem::replace(&mut self.active, section);
        if self.started {
            self.total = (rate * 6 / 1000).max(1);
            self.left = self.total;
        }
        self.started = true;
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let y = self
            .active
            .as_mut()
            .map_or(x, |b| b.process_sample(x.into()) as f32);
        if self.left == 0 {
            return y;
        }
        let old = self
            .previous
            .as_mut()
            .map_or(x, |b| b.process_sample(x.into()) as f32);
        self.left -= 1;
        y + (old - y) * (self.left as f32 / self.total as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::engineering::analysis::FilterChain;

    #[test]
    fn live_filter_matches_plot_for_each_mode_and_sample_rate() {
        let params = Parameters::default();
        for rate in [44100, 48000, 88200, 96000] {
            for mode in 0..FILTERS.len() {
                for q in [0.1, 0.707, 3.5, 25.] {
                    let settings = Noise {
                        mode,
                        q,
                        ..Noise::default()
                    };
                    params.publish(settings);
                    let mut live = LiveFilter::default();
                    live.set(params.stage(), rate);
                    let mut reference =
                        FilterChain::new(rate.into(), settings.stage().as_slice()).unwrap();
                    for &hz in &[80., 1000., 15000.] {
                        let mut signal = (0..12000)
                            .map(|i| (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin())
                            .collect::<Vec<_>>();
                        let actual = signal.iter().map(|&x| live.process(x)).collect::<Vec<_>>();
                        reference.process(&mut signal);
                        assert_eq!(signal, actual);
                        let power = actual[8000..]
                            .iter()
                            .map(|&x| (x as f64).powi(2))
                            .sum::<f64>();
                        let gain = (power / 2000.).sqrt();
                        let expected = reference.gain_at(hz as f64).unwrap();
                        assert!(
                            (gain - expected).abs() < 0.023 * expected.max(0.1),
                            "{mode} Q {q} at {hz} Hz: {gain} vs {expected}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn bypass_is_exact_and_transitions_carry_the_old_signal() {
        let rate = 48000;
        let mut live = LiveFilter::default();
        live.set(None, rate);
        assert_eq!(live.process(0.4), 0.4);
        live.set(
            Noise {
                mode: 1,
                hz: 45.,
                ..Noise::default()
            }
            .stage(),
            rate,
        );
        assert!(live.process(0.4) > 0.395);
        for _ in 0..1000 {
            assert!(live.process(-0.2).is_finite());
        }
        live.set(None, rate);
        for _ in 0..289 {
            live.process(0.4);
        }
        assert_eq!(live.process(-0.5), -0.5);
    }
}
