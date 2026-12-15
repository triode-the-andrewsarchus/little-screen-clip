//! Offset tuning moves the zero-IF spike out of the selected channel.
//! 9.6 MS/s → 240 kHz complex IF → 48 kHz mono audio.
use rustfft::{Fft, FftPlanner, num_complex::Complex32 as C};
use std::{
    f32::consts::{PI, TAU},
    sync::Arc,
};
pub const RATE: usize = 9_600_000;
pub const BLOCK: usize = RATE / 100;
pub const FFT: usize = 8192;
pub const IF: i32 = 240000;
const AUDIO: f32 = 48000.;
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Mode {
    #[default]
    Wfm,
    Nfm,
    Am,
    Usb,
    Lsb,
    Cw,
}
impl Mode {
    pub const ALL: [Self; 6] = [
        Self::Wfm,
        Self::Nfm,
        Self::Am,
        Self::Usb,
        Self::Lsb,
        Self::Cw,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Wfm => "WFM",
            Self::Nfm => "NFM",
            Self::Am => "AM",
            Self::Usb => "USB",
            Self::Lsb => "LSB",
            Self::Cw => "CW",
        }
    }
    pub fn band(self) -> (f32, f32) {
        match self {
            Self::Wfm => (0., 100000.),
            Self::Nfm => (0., 7500.),
            Self::Am => (0., 5000.),
            Self::Usb => (1650., 1350.),
            Self::Lsb => (-1650., 1350.),
            Self::Cw => (0., 400.),
        }
    }
}

struct Filter {
    history: Vec<C>,
    weights: Vec<C>,
}
impl Filter {
    // Evaluate the windowed sinc only at retained samples. At the first
    // decimator's exact 1-cycle-per-output offset the mixer folds into taps.
    fn new(n: usize, rate: f32, cutoff: f32, shift: f32) -> Self {
        let mut sum = 0.;
        let mut weights = (0..n)
            .map(|i| {
                let t = i as f32 - (n / 2) as f32;
                let x = TAU * cutoff * t / rate;
                let sinc = if x == 0. { 1. } else { x.sin() / x };
                let value = sinc * (0.5 + 0.5 * (TAU * t / n as f32).cos());
                sum += value;
                C::from_polar(value, -TAU * shift * t / rate)
            })
            .collect::<Vec<_>>();
        for w in &mut weights {
            *w /= sum;
        }
        Self {
            weights,
            history: vec![C::default(); n - 1],
        }
    }
    fn process(&mut self, input: &[C], step: usize, out: &mut Vec<C>) {
        self.history.extend_from_slice(input);
        out.clear();
        for window in self.history.windows(self.weights.len()).step_by(step) {
            let mut v = C::default();
            for (&s, &w) in window.iter().zip(&self.weights) {
                v += s * w;
            }
            out.push(v);
        }
        self.history.drain(..input.len());
    }
}

pub struct Frame {
    pub bins: Vec<f32>,
    pub number: u32,
    pub level: f32,
}
pub struct Decoder {
    mode: Mode,
    first: Filter,
    second: Filter,
    raw: Vec<C>,
    baseband: Vec<C>,
    channel: Vec<C>,
    previous: C,
    dc: f32,
    low: f32,
    power: f32,
    phase: f32,
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    blocks: u32,
}

impl Decoder {
    pub fn new(mode: Mode, offset: i32) -> Self {
        let (center, width) = mode.band();
        let taps = match mode {
            Mode::Wfm => 101,
            Mode::Am | Mode::Nfm => 241,
            _ => 801,
        };
        Self {
            mode,
            first: Filter::new(321, RATE as f32, 105000., offset as f32),
            second: Filter::new(
                taps,
                IF as f32,
                if mode == Mode::Wfm { 15000. } else { width },
                center,
            ),
            raw: Vec::with_capacity(BLOCK),
            baseband: Vec::new(),
            channel: Vec::new(),
            previous: C::default(),
            dc: 0.,
            low: 0.,
            power: 0.,
            phase: 0.,
            fft: FftPlanner::new().plan_fft_forward(FFT),
            window: (0..FFT)
                .map(|i| (1. - (TAU * i as f32 / FFT as f32).cos()) / FFT as f32)
                .collect(),
            blocks: 0,
        }
    }

    pub fn decode(&mut self, bytes: &[u8], mut sample: impl FnMut(f32, f32)) -> Option<Frame> {
        self.raw.clear();
        self.raw.extend(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| C::new(p[0] as i8 as f32, p[1] as i8 as f32) / 128.),
        );
        self.first.process(&self.raw, 40, &mut self.baseband);
        let wide = self.mode == Mode::Wfm;
        if wide {
            self.power = power(&self.baseband);
            for s in &mut self.baseband {
                *s = C::new(fm(s, &mut self.previous, IF as f32, 75000.), 0.);
            }
        }
        self.second.process(&self.baseband, 5, &mut self.channel);
        if !wide {
            self.power = power(&self.channel);
        }
        let level = 10. * self.power.max(1e-12).log10();
        let gain = 0.35 / self.power.max(1e-8).sqrt();
        for &s in &self.channel {
            let x = match self.mode {
                Mode::Wfm => {
                    self.low += 0.2425 * (s.re - self.low);
                    self.low
                }
                Mode::Nfm => fm(&s, &mut self.previous, AUDIO, 5000.),
                Mode::Am => s.norm() * gain,
                Mode::Usb | Mode::Lsb => s.re * gain,
                Mode::Cw => {
                    self.phase = (self.phase + TAU * 700. / AUDIO) % TAU;
                    (s * C::from_polar(gain, self.phase)).re
                }
            };
            self.dc += 0.005 * (x - self.dc);
            sample((x - self.dc).clamp(-1., 1.), level);
        }
        self.blocks = self.blocks.wrapping_add(1);
        if !self.blocks.is_multiple_of(4) {
            return None;
        }
        let mut bins = vec![0f32; FFT];
        for chunk in self.raw.as_chunks_mut::<FFT>().0.iter_mut().take(4) {
            let bias = chunk.iter().sum::<C>() / FFT as f32;
            for (s, &w) in chunk.iter_mut().zip(&self.window) {
                *s = (*s - bias) * w;
            }
            self.fft.process(chunk);
            for (b, s) in bins.iter_mut().zip(chunk) {
                *b += s.norm_sqr() * 0.25;
            }
        }
        bins.rotate_left(FFT / 2);
        for b in &mut bins {
            *b = 10. * b.max(1e-12).log10();
        }
        Some(Frame {
            bins,
            level,
            number: self.blocks / 4,
        })
    }
}
fn power(data: &[C]) -> f32 {
    data.iter().map(C::norm_sqr).sum::<f32>() / data.len() as f32
}
fn fm(s: &C, prev: &mut C, rate: f32, deviation: f32) -> f32 {
    let product = *s * prev.conj();
    *prev = *s;
    product.arg() * rate / (2. * PI * deviation)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(mode: Mode, side: f64) -> (f32, f32, usize) {
        let mut d = Decoder::new(mode, IF);
        let mut audio = Vec::new();
        let mut peak = 0;
        let mut db = 0.;
        for block in 0..4 {
            let mut bytes = Vec::with_capacity(BLOCK * 2);
            for j in 0..BLOCK {
                let t = std::f64::consts::TAU * (block * BLOCK + j) as f64 / RATE as f64;
                let m = 1000. * t;
                let (a, p) = match mode {
                    Mode::Wfm => (80., 30. * m.sin()),
                    Mode::Nfm => (80., 2. * m.sin()),
                    Mode::Am => (65. + 30. * m.cos(), 0.),
                    Mode::Cw => (80., 0.),
                    _ => (80., side * m),
                };
                let x = t * IF as f64 + p;
                bytes.extend([(x.cos() * a) as i8 as u8, (x.sin() * a) as i8 as u8]);
            }
            audio.clear();
            if let Some(f) = d.decode(&bytes, |s, _| audio.push(s)) {
                db = f.level;
                peak = f
                    .bins
                    .iter()
                    .enumerate()
                    .max_by(|a, b| a.1.total_cmp(b.1))
                    .unwrap()
                    .0;
            }
        }
        assert_eq!(audio.len(), 480);
        let hz = if mode == Mode::Cw { 700. } else { 1000. };
        let a = audio
            .iter()
            .enumerate()
            .map(|(i, s)| C::from_polar(*s, TAU * hz * i as f32 / AUDIO))
            .sum::<C>()
            .norm()
            / 240.;
        (a, db, peak)
    }
    #[test]
    fn recovers_modulation_and_locates_rf_carrier() {
        for mode in Mode::ALL {
            let (a, db, peak) = tone(mode, if mode == Mode::Lsb { -1. } else { 1. });
            assert!(a > 0.09 && db > -12., "{mode:?} {a} {db}");
            if mode == Mode::Am {
                assert_eq!(peak, FFT / 2 + 205);
            }
        }
    }
    #[test]
    fn sidebands_reject_the_other_voice() {
        assert!(tone(Mode::Usb, -1.).1 < -45.);
        assert!(tone(Mode::Lsb, 1.).1 < -45.);
    }
}
