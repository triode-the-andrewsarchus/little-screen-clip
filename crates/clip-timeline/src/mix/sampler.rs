//! A planar read window and a normalized polyphase low-pass filter. Absolute
//! source positions make seeks, block boundaries and offline renders agree.
use super::Frame;
use crate::{Audio, PageCache};
use std::f64::consts::PI;

const PHASES: usize = 512;
const MAX_WINDOW: usize = 1 << 20;

struct Kernel {
    radius: usize,
    taps: Vec<f32>,
}

impl Kernel {
    fn new(ratio: f64) -> Self {
        let radius = (24. * ratio).ceil().clamp(24., 160.) as usize;
        let mut taps = Vec::with_capacity((PHASES + 1) * 2 * radius);
        // Leave a transition band below the output Nyquist frequency.
        let cutoff = if ratio > 1. { 0.94 / ratio } else { 1. };
        for phase in 0..=PHASES {
            let start = taps.len();
            let mut sum = 0.;
            for tap in 0..2 * radius {
                let t = (tap + 1) as f64 - radius as f64 - phase as f64 / PHASES as f64;
                let u = PI * t / radius as f64;
                let window = 0.42 + 0.5 * u.cos() + 0.08 * (2. * u).cos();
                let sinc = if t.abs() < 1e-12 {
                    cutoff
                } else {
                    (PI * t * cutoff).sin() / (PI * t)
                };
                let v = (sinc * window) as f32;
                sum += v;
                taps.push(v);
            }
            for v in &mut taps[start..] {
                *v /= sum;
            }
        }
        Self { radius, taps }
    }
    fn sample(&self, data: &[f32], pos: f64) -> f32 {
        let start = pos as usize + 1 - self.radius;
        let phase = (pos.fract() * PHASES as f64).round() as usize;
        let len = 2 * self.radius;
        let taps = &self.taps[phase * len..(phase + 1) * len];
        let samples = &data[start..start + len];
        samples.iter().zip(taps).map(|(v, t)| v * t).sum()
    }
}

#[derive(Default)]
pub(super) struct Sampler {
    pub cache: PageCache,
    kernels: Vec<(u32, Kernel)>,
    scratch: Vec<f32>,
}

impl Sampler {
    /// Convert to a stereo bus, preserving the original multichannel asset in
    /// the project. Positions are in *source frames*, potentially descending.
    pub fn sample(
        &mut self,
        audio: &Audio,
        positions: &[f64],
        speed: f64,
        out: &mut [Frame],
    ) -> Result<(), String> {
        if positions.is_empty() {
            return Ok(());
        }
        let fast =
            (speed - 1.).abs() < 1e-10 && positions.iter().all(|&p| (p - p.round()).abs() < 1e-7);
        let kernel = (!fast).then(|| self.kernel(speed));
        let kernel = kernel.map(|index| &self.kernels[index].1);
        let (origin, length) = window(positions, kernel.map_or(0, |k| k.radius))?;
        self.scratch.resize(length, 0.);
        let skip = (-origin).clamp(0, length as i64) as usize;
        self.scratch[..skip].fill(0.);
        out.fill([0.; 2]);
        for ch in 0..audio.channels() {
            audio.read_cached(
                ch,
                origin.max(0) as u64,
                &mut self.scratch[skip..],
                &mut self.cache,
            )?;
            let [l, r] = matrix(audio.channels(), ch);
            for (dst, &p) in out.iter_mut().zip(positions) {
                if p < -1e-7 || p >= audio.frames() as f64 {
                    continue;
                }
                let x = p - origin as f64;
                let value = match kernel {
                    Some(k) => k.sample(&self.scratch, x),
                    None => self.scratch[x.round() as usize],
                };
                dst[0] += l * value;
                dst[1] += r * value;
            }
        }
        Ok(())
    }
    fn kernel(&mut self, speed: f64) -> usize {
        // Round bandwidth conservatively for continuously modulated voices.
        let key = (speed.max(1.) * 64.).ceil() as u32;
        if let Some(i) = self.kernels.iter().position(|(k, _)| *k == key) {
            return i;
        }
        if self.kernels.len() >= 16 {
            self.kernels.remove(0);
        }
        self.kernels.push((key, Kernel::new(key as f64 / 64.)));
        self.kernels.len() - 1
    }
}

fn window(positions: &[f64], radius: usize) -> Result<(i64, usize), String> {
    let lo = positions.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = positions.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if !(0.0..=MAX_WINDOW as f64).contains(&(hi - lo)) || hi.abs() > 1e15 || lo.abs() > 1e15 {
        return Err("Source playback rate exceeds the render window".into());
    }
    let origin = lo.floor() as i64 - radius as i64;
    let len = (hi.ceil() as i64 - origin) as usize + radius + 2;
    Ok((origin, len))
}

/// Standard file order (L, R, C, LFE, surrounds). Fold surrounds at -3 dB
/// into the corresponding side. Quadraphonic sources have no center or LFE.
fn matrix(n: usize, ch: usize) -> Frame {
    let side = std::f32::consts::FRAC_1_SQRT_2;
    match (n, ch) {
        (1, _) => [1., 1.],
        (_, 0) => [1., 0.],
        (_, 1) => [0., 1.],
        (4, 2) => [side, 0.],
        (4, 3) => [0., side],
        (_, 2) => [side, side],
        (5, 3) => [side, 0.],
        (5, 4) => [0., side],
        (_, 3) => [0.31622776; 2],
        (7, 4) => [0.5; 2],
        (7, 5) => [side, 0.],
        (7, 6) => [0., side],
        (_, i) if i.is_multiple_of(2) => [side, 0.],
        _ => [0., side],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_aliases_and_preserves_dc() {
        let mut s = Sampler::default();
        let mut dst = vec![[0.; 2]; 128];
        let p: Vec<_> = (0..128).map(|i| 64.25 + i as f64 * 2.).collect();
        let source = Audio::planar(
            96000,
            vec![
                vec![0.75; 512],
                (0..512)
                    .map(|i| if i % 2 == 0 { 1. } else { -1. })
                    .collect(),
            ],
        )
        .unwrap();
        s.sample(&source, &p, 2., &mut dst).unwrap();
        assert!(
            dst.iter()
                .all(|[l, r]| (*l - 0.75).abs() < 1e-5 && r.abs() < 1e-4)
        );
    }
}
