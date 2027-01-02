//! Spectral dynamics applies a separate gain envelope to each FFT bin.
//! See the [spectral dynamics workflow](https://www.fabfilter.com/help/pro-q/using/spectral-dynamics)
//! for the distinction between frequency-selective and whole-band dynamics.

use std::{f32::consts::FRAC_1_SQRT_2, f64::consts::PI, sync::Arc};

use realfft::{RealFftPlanner, RealToComplex};

use super::{Band, Channel, Design, MAX_BANDS, Shape};
use crate::spectral::{Complex32, Stft};

/// Applies additional, frequency-selective gain to audio after static EQ.
/// Detection uses the input spectrum before any of these dynamic bands.
/// Each instance caps its transform at 4096 frames and its active bands at
/// [MAX_BANDS]. The largest program and key working buffers total about
/// 1.4 MiB, plus FFT plans and scratch space.
pub struct Selective {
    stft: Option<Stft>,
    key: Option<KeySpectrum>,
    internal: Vec<LevelSet>,
    bands: Vec<SpectralBand>,
    amplitude_scale: f32,
    next_frame: Option<i64>,
}

impl Selective {
    pub fn new(bands: &[Band], rate: u32) -> Result<Self, String> {
        if bands.len() > MAX_BANDS || !(1000..=768_000).contains(&rate) {
            return Err("Invalid spectral EQ rate or band count".into());
        }
        let window = (rate as usize)
            .div_ceil(24)
            .next_power_of_two()
            .clamp(128, 4096);
        let mut active = Vec::new();
        for (index, band) in bands.iter().enumerate() {
            if band.enabled && band.dynamics.spectral && band.dynamic() {
                if !band.valid() {
                    return Err(format!("Invalid spectral EQ band {}", index + 1));
                }
                active.push(SpectralBand::new(index, band, rate, window));
            }
        }
        let amplitude_scale = (2.0
            / (0..window)
                .map(|i| window_value(i, window) as f64)
                .sum::<f64>()) as f32;
        let stft = (!active.is_empty())
            .then(|| Stft::new(rate, window))
            .transpose()?;
        let internal =
            vec![LevelSet::default(); stft.as_ref().map_or(0, |stft| stft.window() / 2 + 1)];
        Ok(Self {
            stft,
            key: active
                .iter()
                .any(|band| band.external)
                .then(|| KeySpectrum::new(window)),
            bands: active,
            internal,
            amplitude_scale,
            next_frame: None,
        })
    }

    /// Keep the analysis window, overlap and per-bin gain history when a
    /// live band is moved. The caller has verified the detector layout.
    pub(crate) fn retune(&mut self, old: &[Band], new: &[Band], rate: u32) {
        let Some(stft) = self.stft.as_ref() else {
            return;
        };
        for slot in &mut self.bands {
            let i = slot.index;
            if old[i] == new[i] {
                continue;
            }
            let mut next = SpectralBand::new(i, &new[i], rate, stft.window());
            next.adaptive_threshold = slot.adaptive_threshold;
            next.meter = slot.meter;
            let mut before = slot.bins.iter().peekable();
            for bin in &mut next.bins {
                while before.peek().is_some_and(|b| b.index < bin.index) {
                    before.next();
                }
                if let Some(prev) = before.next_if(|b| b.index == bin.index) {
                    bin.gain = prev.gain;
                }
            }
            *slot = next;
        }
    }

    /// Number of delayed frames. Pre-roll and flush audio as for [Stft].
    /// Detector ballistics can take longer than one window to warm up after a seek.
    pub fn latency(&self) -> usize {
        self.stft.as_ref().map_or(0, Stft::latency)
    }

    /// Signed peak gain in the most recent window, at the original band index.
    pub fn meter(&self, index: usize) -> f32 {
        self.bands
            .iter()
            .find(|band| band.index == index)
            .map_or(0.0, |band| band.meter)
    }

    /// Process a contiguous block on the project frame grid. A supplied key
    /// must align with the block. Without a key, all bands use the program
    /// audio for detection. Discontinuities reset detector and meter history.
    pub fn process(
        &mut self,
        start: i64,
        frames: &mut [[f32; 2]],
        key: Option<&[[f32; 2]]>,
    ) -> Result<(), String> {
        let Some(stft) = &mut self.stft else {
            return Ok(());
        };
        if frames.is_empty() {
            return Ok(());
        }
        let key = key.filter(|_| self.key.is_some());
        let (end, bound) = validate_block(start, frames, key, stft.window())?;
        if self.next_frame != Some(start) {
            for band in &mut self.bands {
                band.reset();
            }
            if let Some(analyzer) = &mut self.key {
                analyzer.ring.fill([0.0; 2]);
            }
        }
        let mut offset = 0;
        let hop = stft.hop();
        while offset < frames.len() {
            let position = start + offset as i64;
            let to_hop = hop - (position as usize & (hop - 1));
            let next = (offset + to_hop).min(frames.len());
            let chunk = &mut frames[offset..next];
            let external = if let Some(analyzer) = &mut self.key {
                let source = key.map_or(&*chunk, |samples| &samples[offset..next]);
                analyzer.push(
                    position,
                    source,
                    chunk.len() == to_hop && key.is_some(),
                    self.amplitude_scale,
                )?
            } else {
                None
            };
            let internal = &mut self.internal;
            let bands = &mut self.bands;
            let amplitude_scale = self.amplitude_scale;
            stft.process(position, chunk, |_, left, right| {
                measure(internal, left, right, amplitude_scale);
                let internal = internal.as_slice();
                for band in &mut *bands {
                    let levels = if band.external {
                        external.unwrap_or(internal)
                    } else {
                        internal
                    };
                    band.apply(levels, left, right, bound);
                }
            })?;
            offset = next;
        }
        self.next_frame = Some(end);
        Ok(())
    }
}

fn validate_block(
    start: i64,
    frames: &[[f32; 2]],
    key: Option<&[[f32; 2]]>,
    window: usize,
) -> Result<(i64, f32), String> {
    let len = i64::try_from(frames.len()).map_err(|_| "Spectral EQ block too long")?;
    let end = start
        .checked_add(len)
        .ok_or("Spectral EQ block time overflow")?;
    start
        .checked_sub(window as i64)
        .ok_or("Spectral EQ block time underflow")?;
    if key.is_some_and(|key| key.len() != frames.len()) {
        return Err("Spectral EQ key length differs from the audio block".into());
    }
    // Leave headroom for butterflies and the inverse sum in the f32 FFT.
    let bound = f32::MAX / (64 * window) as f32;
    if !frames
        .iter()
        .chain(key.into_iter().flatten())
        .flatten()
        .all(|sample| sample.abs() <= bound)
    {
        return Err("Spectral EQ input exceeds the finite processing range".into());
    }
    Ok((end, bound))
}

fn window_value(index: usize, window: usize) -> f32 {
    (PI * index as f64 / window as f64).sin() as f32
}

#[derive(Clone, Copy, Default)]
struct Level {
    power: f64,
    db: f32,
}

type LevelSet = [Level; 5];

fn lane(channel: Channel) -> usize {
    match channel {
        Channel::Stereo => 0,
        Channel::Left => 1,
        Channel::Right => 2,
        Channel::Mid => 3,
        Channel::Side => 4,
    }
}

fn measure(levels: &mut [LevelSet], left: &[Complex32], right: &[Complex32], scale: f32) {
    let nyquist = levels.len() - 1;
    for (index, ((set, &left), &right)) in levels.iter_mut().zip(left).zip(right).enumerate() {
        let scale = if index == 0 || index == nyquist {
            scale * 0.5
        } else {
            scale
        };
        let power = |value: Complex32| {
            let re = f64::from(value.re) * f64::from(scale);
            let im = f64::from(value.im) * f64::from(scale);
            re * re + im * im
        };
        let l = power(left);
        let r = power(right);
        *set = [
            l.max(r),
            l,
            r,
            power((left + right) * FRAC_1_SQRT_2),
            power((left - right) * FRAC_1_SQRT_2),
        ]
        .map(|power| Level {
            power,
            db: (10.0 * power.max(1e-16).log10()) as f32,
        });
    }
}

struct SpectralBand {
    index: usize,
    channel: Channel,
    external: bool,
    range: f32,
    knee: f32,
    threshold: f32,
    attack: f32,
    release: f32,
    auto_step: Option<f32>,
    adaptive_threshold: Option<f32>,
    weight_sum: f64,
    bins: Box<[WeightedBin]>,
    meter: f32,
}

struct WeightedBin {
    index: u16,
    weight: f32,
    gain: f32,
}

impl SpectralBand {
    fn new(index: usize, band: &Band, rate: u32, window: usize) -> Self {
        let settings = band.dynamics;
        let bins = mask(band, rate, window);
        let response = |ms: f32| {
            let delta = (window / 4) as f64 * 1000.0 / f64::from(rate);
            -(-delta / f64::from(ms)).exp_m1() as f32
        };
        Self {
            index,
            channel: band.channel,
            external: settings.external,
            range: settings.range_db,
            knee: settings.knee_db,
            threshold: settings.threshold_db,
            attack: response(settings.attack_ms),
            release: response(settings.release_ms),
            auto_step: settings.auto.then(|| response(400.0)),
            adaptive_threshold: None,
            weight_sum: bins.iter().map(|bin| f64::from(bin.weight.abs())).sum(),
            bins,
            meter: 0.0,
        }
    }

    fn reset(&mut self) {
        self.adaptive_threshold = None;
        self.meter = 0.0;
        for bin in &mut self.bins {
            bin.gain = 0.0;
        }
    }

    fn apply(
        &mut self,
        levels: &[LevelSet],
        left: &mut [Complex32],
        right: &mut [Complex32],
        bound: f32,
    ) {
        let lane = lane(self.channel);
        let threshold = self.threshold(levels, lane);
        let range = self.range.abs();
        self.meter = 0.0;
        for bin in &mut self.bins {
            let index = usize::from(bin.index);
            let excess = (levels[index][lane].db - threshold).max(0.0);
            let depth = if excess < self.knee {
                excess * excess / (2.0 * self.knee)
            } else {
                excess - 0.5 * self.knee
            };
            let target = depth.min(range) * self.range.signum() * bin.weight;
            let response = if target.abs() > bin.gain.abs() {
                self.attack
            } else {
                self.release
            };
            bin.gain += (target - bin.gain) * response;
            if bin.gain.abs() < 1e-6 {
                bin.gain = 0.0;
                continue;
            }
            if bin.gain.abs() > self.meter.abs() {
                self.meter = bin.gain;
            }
            let gain = (bin.gain * (std::f32::consts::LOG2_10 / 20.0)).exp2();
            apply_gain(
                self.channel,
                &mut left[index],
                &mut right[index],
                gain,
                bound,
            );
        }
    }

    fn threshold(&mut self, levels: &[LevelSet], lane: usize) -> f32 {
        let Some(step) = self.auto_step else {
            return self.threshold;
        };
        let power: f64 = self
            .bins
            .iter()
            .map(|bin| levels[usize::from(bin.index)][lane].power * f64::from(bin.weight.abs()))
            .sum();
        // Give very narrow bands a neighborhood floor so one isolated bin
        // cannot set its own threshold above itself.
        let mean = power / self.weight_sum.max(8.0);
        let target = (10.0 * mean.max(1e-16).log10() + 6.0).clamp(-80.0, 0.0) as f32;
        let previous = self.adaptive_threshold.unwrap_or(target);
        let threshold = previous + (target - previous) * step;
        self.adaptive_threshold = Some(threshold);
        threshold
    }
}

fn mask(band: &Band, rate: u32, window: usize) -> Box<[WeightedBin]> {
    const REFERENCE_DB: f64 = 12.0;
    let design = Design::new(
        band.shape,
        f64::from(band.hz),
        REFERENCE_DB,
        f64::from(band.q),
        f64::from(band.slope),
        f64::from(rate),
    );
    let step = f64::from(rate) / window as f64;
    let center = f64::from(band.hz).min(f64::from(rate) * 0.49999);
    let tilt = matches!(band.shape, Shape::Tilt | Shape::FlatTilt);
    (0..=window / 2)
        .filter_map(|index| {
            let hz = index as f64 * step;
            let hz = if band.shape == Shape::Bell && (hz - center).abs() <= step * 0.5 {
                center
            } else {
                hz
            };
            let (re, im) = design.response(hz);
            let limit = if tilt { -1.0 } else { 0.0 };
            let weight =
                (20.0 / REFERENCE_DB * re.hypot(im).max(1e-12).log10()).clamp(limit, 1.0) as f32;
            (weight.abs() >= 0.001).then_some(WeightedBin {
                index: index as u16,
                weight,
                gain: 0.0,
            })
        })
        .collect()
}

fn apply_gain(
    channel: Channel,
    left: &mut Complex32,
    right: &mut Complex32,
    gain: f32,
    bound: f32,
) {
    let limit = |value: Complex32| {
        Complex32::new(value.re.clamp(-bound, bound), value.im.clamp(-bound, bound))
    };
    match channel {
        Channel::Stereo => {
            *left = limit(*left * gain);
            *right = limit(*right * gain);
        }
        Channel::Left => *left = limit(*left * gain),
        Channel::Right => *right = limit(*right * gain),
        Channel::Mid | Channel::Side => {
            let sign = if channel == Channel::Mid { 1.0 } else { -1.0 };
            let delta = (*left + *right * sign) * ((gain - 1.0) * 0.5);
            *left = limit(*left + delta);
            *right = limit(*right + delta * sign);
        }
    }
}

struct KeySpectrum {
    ring: Vec<[f32; 2]>,
    window: Vec<f32>,
    time: Vec<f32>,
    bins: [Vec<Complex32>; 2],
    scratch: Vec<Complex32>,
    levels: Vec<LevelSet>,
    plan: Arc<dyn RealToComplex<f32>>,
}

impl KeySpectrum {
    fn new(window: usize) -> Self {
        let plan = RealFftPlanner::new().plan_fft_forward(window);
        Self {
            ring: vec![[0.0; 2]; window],
            window: (0..window).map(|i| window_value(i, window)).collect(),
            time: plan.make_input_vec(),
            bins: std::array::from_fn(|_| plan.make_output_vec()),
            scratch: plan.make_scratch_vec(),
            levels: vec![LevelSet::default(); window / 2 + 1],
            plan,
        }
    }

    fn push(
        &mut self,
        start: i64,
        frames: &[[f32; 2]],
        transform: bool,
        scale: f32,
    ) -> Result<Option<&[LevelSet]>, String> {
        let mask = self.window.len() - 1;
        let start = start as usize & mask;
        for (index, &frame) in frames.iter().enumerate() {
            self.ring[(start + index) & mask] = frame;
        }
        if !transform {
            return Ok(None);
        }
        let first = (start + frames.len()) & mask;
        for (channel, bins) in self.bins.iter_mut().enumerate() {
            for (index, (sample, window)) in self.time.iter_mut().zip(&self.window).enumerate() {
                *sample = self.ring[(first + index) & mask][channel] * window;
            }
            self.plan
                .process_with_scratch(&mut self.time, bins, &mut self.scratch)
                .map_err(|_| "Spectral EQ key FFT failed")?;
        }
        measure(&mut self.levels, &self.bins[0], &self.bins[1], scale);
        Ok(Some(&self.levels))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Dynamics;
    use super::*;
    use std::f64::consts::TAU;

    const RATE: u32 = 48_000;
    const TONE: f64 = 1500.0;
    const SECOND: f64 = 1875.0;
    const FRAMES: usize = 24_576;

    fn band(channel: Channel, range_db: f32) -> Band {
        Band {
            channel,
            q: 0.4,
            dynamics: Dynamics {
                spectral: true,
                range_db,
                auto: false,
                threshold_db: -33.0,
                attack_ms: 2.0,
                release_ms: 30.0,
                knee_db: 2.0,
                ..Dynamics::default()
            },
            ..Band::new(Shape::Bell, TONE as f32, 0.0)
        }
    }

    fn sine(index: usize, frequency: f64) -> f32 {
        (TAU * index as f64 * frequency / f64::from(RATE)).sin() as f32
    }

    fn level(frames: &[[f32; 2]], channel: Channel, frequency: f64) -> f32 {
        let (re, im) = frames
            .iter()
            .enumerate()
            .fold((0.0, 0.0), |(re, im), (i, &[l, r])| {
                let v = f64::from(match channel {
                    Channel::Left | Channel::Stereo => l,
                    Channel::Right => r,
                    Channel::Mid => (l + r) * FRAC_1_SQRT_2,
                    Channel::Side => (l - r) * FRAC_1_SQRT_2,
                });
                let (sin, cos) = (TAU * i as f64 * frequency / f64::from(RATE)).sin_cos();
                (re + v * cos, im + v * sin)
            });
        (2.0 * re.hypot(im) / frames.len() as f64) as f32
    }

    fn render(
        eq: &mut Selective,
        frames: &mut [[f32; 2]],
        key: Option<&[[f32; 2]]>,
        stride: usize,
    ) {
        for offset in (0..frames.len()).step_by(stride) {
            let end = (offset + stride).min(frames.len());
            eq.process(
                offset as i64,
                &mut frames[offset..end],
                key.map(|key| &key[offset..end]),
            )
            .unwrap();
        }
    }

    fn steady(frames: &[[f32; 2]]) -> &[[f32; 2]] {
        &frames[12_288..20_480]
    }

    #[test]
    fn cuts_and_boosts_only_the_loud_components_inside_the_same_band() {
        for range in [-12.0, 12.0] {
            let mut effect = Selective::new(&[band(Channel::Stereo, range)], RATE).unwrap();
            let source: Vec<_> = (0..FRAMES)
                .map(|i| [sine(i, TONE) * 0.65 + sine(i, SECOND) * 0.006; 2])
                .collect();
            let mut output = source.clone();
            render(&mut effect, &mut output, None, 223);
            let loud = level(steady(&output), Channel::Left, TONE);
            let quiet = level(steady(&output), Channel::Left, SECOND);
            assert!((quiet - 0.006).abs() < 0.0008, "quiet component {quiet}");
            if range < 0.0 {
                assert!(loud < 0.27, "loud component {loud}");
                assert!(effect.meter(0) < -11.0);
            } else {
                assert!(loud > 1.5, "loud component {loud}");
                assert!(effect.meter(0) > 11.0);
            }
        }
    }

    #[test]
    fn external_key_is_frequency_selective_and_block_size_independent() {
        let mut config = band(Channel::Stereo, -12.0);
        config.dynamics.external = true;
        let source: Vec<_> = (0..FRAMES)
            .map(|i| [0.32 * (sine(i, TONE) + sine(i, SECOND)); 2])
            .collect();
        let key: Vec<_> = (0..FRAMES).map(|i| [sine(i, TONE) * 0.8; 2]).collect();
        let mut first = source.clone();
        let mut second = source.clone();
        let mut internal = source;
        render(
            &mut Selective::new(&[config], RATE).unwrap(),
            &mut first,
            Some(&key),
            127,
        );
        render(
            &mut Selective::new(&[config], RATE).unwrap(),
            &mut second,
            Some(&key),
            471,
        );
        render(
            &mut Selective::new(&[config], RATE).unwrap(),
            &mut internal,
            None,
            512,
        );

        assert_eq!(first, second);
        assert!(level(steady(&first), Channel::Left, TONE) < 0.14);
        assert!((level(steady(&first), Channel::Left, SECOND) - 0.32).abs() < 0.005);
        assert!(level(steady(&internal), Channel::Left, SECOND) < 0.15);
    }

    #[test]
    fn channel_modes_preserve_the_unselected_component() {
        for (selected, other) in [
            (Channel::Left, Channel::Right),
            (Channel::Right, Channel::Left),
            (Channel::Mid, Channel::Side),
            (Channel::Side, Channel::Mid),
        ] {
            let source: Vec<_> = (0..FRAMES)
                .map(|i| [sine(i, TONE) * 0.6, sine(i, TONE) * 0.2])
                .collect();
            let mut output = source.clone();
            render(
                &mut Selective::new(&[band(selected, -12.0)], RATE).unwrap(),
                &mut output,
                None,
                512,
            );
            let unaffected = level(steady(&source), other, TONE);
            let output_other = level(steady(&output), other, TONE);
            assert!((output_other - unaffected).abs() < 1e-5, "{selected:?}");
            assert!(
                level(steady(&output), selected, TONE)
                    < 0.5 * level(steady(&source), selected, TONE)
            );
        }
    }

    #[test]
    fn auto_threshold_tracks_signal_and_release_retains_history() {
        let mut config = band(Channel::Stereo, -12.0);
        config.dynamics.threshold_db = -8.0;
        config.dynamics.auto = true;
        config.dynamics.release_ms = 100.0;
        let mut effect = Selective::new(&[config], RATE).unwrap();
        let mut quiet_tone: Vec<_> = (0..FRAMES).map(|i| [sine(i, TONE) * 0.06; 2]).collect();
        render(&mut effect, &mut quiet_tone, None, 512);
        let engaged = effect.meter(0);
        assert!(engaged < -5.0);
        let mut tail = vec![[0.0; 2]; 6144];
        effect.process(FRAMES as i64, &mut tail, None).unwrap();
        let released = effect.meter(0);
        assert!(released.abs() > 0.5 && released.abs() < engaged.abs());
        effect
            .process(2 * FRAMES as i64, &mut [[0.0; 2]; 1], None)
            .unwrap();
        assert_eq!(effect.meter(0), 0.0);
    }

    #[test]
    fn bypass_has_no_latency_and_invalid_inputs_do_not_advance_state() {
        let disabled = Band {
            enabled: false,
            ..band(Channel::Stereo, -12.0)
        };
        let regular = Band::new(Shape::Bell, 1500.0, -7.0);
        let mut bypass = Selective::new(&[regular, disabled], RATE).unwrap();
        assert_eq!(bypass.latency(), 0);
        let mut passthrough = [[0.4, -0.2]; 8];
        bypass.process(0, &mut passthrough, None).unwrap();
        assert_eq!(passthrough, [[0.4, -0.2]; 8]);

        let mut config = band(Channel::Stereo, -12.0);
        config.dynamics.external = true;
        let mut effect = Selective::new(&[regular, disabled, config], RATE).unwrap();
        assert_eq!(effect.latency(), 2048);
        assert!(effect.process(i64::MAX, &mut [[0.0; 2]], None).is_err());
        assert!(effect.process(0, &mut [[0.0; 2]], Some(&[])).is_err());
        assert!(effect.process(0, &mut [[f32::NAN; 2]], None).is_err());
        let mut loud: Vec<_> = (0..FRAMES).map(|i| [sine(i, TONE) * 0.6; 2]).collect();
        render(&mut effect, &mut loud, None, 512);
        assert_eq!(effect.meter(0), 0.0);
        assert_eq!(effect.meter(1), 0.0);
        assert!(effect.meter(2) < -11.0);
        assert_eq!(effect.meter(3), 0.0);
    }
}
