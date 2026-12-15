//! A guard for the monitored microphone loop only. A note's pitch alone is
//! not evidence of feedback. Look for a narrow peak that stays put as its
//! energy builds over several windows, or stays near clipping. All scratch
//! memory and FFT planning are reserved before the graph starts.
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::sync::Arc;

pub(super) struct Guard {
    fft: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
    taper: Vec<f32>,
    channels: [Channel; 2],
    bin_hz: f32,
    pos: usize,
}
struct Channel {
    bins: Vec<Complex32>,
    energy: f32,
    ringing: Ringing,
}
#[derive(Default)]
struct Ringing {
    bin: usize,
    power: f32,
    floor: f32,
    rising: u8,
    loud: u8,
}
impl Ringing {
    fn observe(&mut self, bin: usize, power: f32) -> bool {
        // Allow one bin of wobble at a bin boundary. Reset the growth
        // evidence on a plateau so a note attack cannot trip the guard.
        if self.bin.abs_diff(bin) > 1 || self.power == 0. {
            *self = Self {
                bin,
                power,
                floor: power,
                ..Self::default()
            };
            return false;
        }
        if power > self.power * 1.08 {
            self.rising = self.rising.saturating_add(1);
        } else {
            self.rising = 0;
            self.floor = power;
        }
        self.bin = bin;
        self.power = power;
        self.loud = if power > 0.30 {
            self.loud.saturating_add(1)
        } else {
            0
        };
        // At least 6 dB of growth, 3 successive rises and −30 dBFS RMS.
        // Also catch a howl already at full level when monitoring starts.
        (self.rising >= 3 && power > self.floor * 4. && power > 0.001) || self.loud >= 7
    }
}
impl Channel {
    fn detect(&mut self, fft: &dyn Fft<f32>, scratch: &mut [Complex32]) -> Option<usize> {
        let power = std::mem::take(&mut self.energy) / self.bins.len() as f32;
        if power < 1e-5 {
            self.ringing = Ringing::default();
            return None;
        }
        fft.process_with_scratch(&mut self.bins, scratch);
        let bins = &self.bins[..self.bins.len() / 2];
        let mut sum = 0.;
        let mut peak = 0.;
        let mut bin = 0;
        for (i, v) in bins.iter().enumerate() {
            let e = v.norm_sqr();
            sum += e;
            if e > peak {
                peak = e;
                bin = i;
            }
        }
        // Three Hann bins collect the energy of one sinusoid, including
        // between-bin frequencies. Ignore DC, rumble and broadband hits.
        if bin < 2
            || bin + 1 >= bins.len()
            || peak + bins[bin - 1].norm_sqr() + bins[bin + 1].norm_sqr() < sum * 0.78
        {
            self.ringing = Ringing::default();
            return None;
        }
        self.ringing.observe(bin, power).then_some(bin)
    }
}
impl Guard {
    pub fn new(rate: u32) -> Self {
        let n = if rate <= 48000 { 1024 } else { 2048 };
        let fft = FftPlanner::new().plan_fft_forward(n);
        Self {
            scratch: vec![Complex32::ZERO; fft.get_inplace_scratch_len()],
            fft,
            taper: (0..n)
                .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())
                .collect(),
            channels: std::array::from_fn(|_| Channel {
                bins: vec![Complex32::ZERO; n],
                energy: 0.,
                ringing: Ringing::default(),
            }),
            bin_hz: rate as f32 / n as f32,
            pos: 0,
        }
    }
    pub fn reset(&mut self) {
        self.pos = 0;
        for channel in &mut self.channels {
            channel.energy = 0.;
            channel.ringing = Ringing::default();
        }
    }
    pub fn sample(&mut self, mic: [f32; 2]) -> Option<u32> {
        let weight = self.taper[self.pos];
        for (channel, value) in self.channels.iter_mut().zip(mic) {
            channel.energy += value * value;
            channel.bins[self.pos] = Complex32::new(weight * value, 0.);
        }
        self.pos += 1;
        if self.pos < self.taper.len() {
            return None;
        }
        self.pos = 0;
        for channel in &mut self.channels {
            if let Some(bin) = channel.detect(&*self.fft, &mut self.scratch) {
                return Some((bin as f32 * self.bin_hz).round() as u32);
            }
        }
        None
    }
}

/// A trip immediately silences both physical monitor outputs. The shared
/// master, tuner, recording feed and analysis remain untouched.
pub(super) struct Monitor<'a> {
    alert: &'a std::sync::atomic::AtomicU32,
    detector: Option<&'a mut Guard>,
    pub(super) muted: bool,
}
impl<'a> Monitor<'a> {
    pub fn prepare(
        c: &'a super::Controls,
        wiring: super::Wiring,
        guard: &'a mut Option<Guard>,
        gains: &mut super::Ramp,
    ) -> Self {
        let alert = &c.feedback_hz;
        // Pair with explicit UI acknowledgment, which first publishes mute.
        let muted = alert.load(std::sync::atomic::Ordering::Acquire) != 0;
        let mut target = c.mix.read(wiring);
        if muted {
            target[super::Monitor] = 0.;
        }
        gains.set(target);
        let detector = if target[super::Monitor] == 0. {
            if let Some(guard) = guard {
                guard.reset();
            }
            None
        } else {
            guard.as_mut()
        };
        Self {
            alert,
            detector,
            muted,
        }
    }
    pub fn output(&mut self, frame: &super::Frame, gain: f32) -> [f32; 2] {
        if self.muted {
            return [0.; 2];
        }
        if let Some(guard) = &mut self.detector
            && let Some(hz) = guard.sample(frame.stages.mic)
        {
            self.alert.store(hz, super::Relaxed);
            self.muted = true;
            guard.reset();
            return [0.; 2];
        }
        frame.audio.map(|v| v * gain)
    }
}
