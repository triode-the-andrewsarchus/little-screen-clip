//! Search for stable stereo loops. A MIDI pitch is a search hint, not an
//! assumption that the instrument is in tune. An uncertain take stays a one-shot.
use super::{Frame, frames, power};
use little_clip_core::audio::{detect_pitch_yin, snap_samples_to_zero_crossing};

struct Search<'a> {
    samples: &'a [Frame],
    rate: u32,
    half: usize,
    period: f32,
    min: usize,
    max: usize,
    channel: usize,
    peak: f32,
}
fn energy(x: Frame) -> f32 {
    x[0] * x[0] + x[1] * x[1]
}
fn distance(a: Frame, b: Frame) -> f32 {
    energy([a[0] - b[0], a[1] - b[1]])
}

impl<'a> Search<'a> {
    fn new(samples: &'a [Frame], rate: u32, key: u8) -> Option<Self> {
        if samples.len() < frames(rate, 300) {
            return None;
        }
        let channels = power(samples);
        let channel = usize::from(channels[1] > channels[0]);
        let desired = 440. * 2f32.powf((f32::from(key) - 69.) / 12.);
        let probe = samples.len() / 4;
        let mono = samples[probe..probe + frames(rate, 60)]
            .iter()
            .map(|f| f[channel])
            .collect::<Vec<_>>();
        let average = mono.iter().sum::<f32>() / mono.len() as f32;
        let variation = mono.iter().map(|x| (x - average).powi(2)).sum::<f32>();
        if variation <= channels[channel] * mono.len() as f32 * 1e-4 {
            return None;
        }
        let pitch = detect_pitch_yin(&mono, rate as f32)
            .filter(|(hz, quality)| *quality > 0.7 && (0.75..1.33).contains(&(*hz / desired)))
            .map_or(desired, |(hz, _)| hz);
        let period = rate as f32 / pitch;
        if period < 2. {
            return None;
        }
        let half = frames(rate, 16).max(period.ceil() as usize);
        let min = frames(rate, 155).max((period * 4.).ceil() as usize);
        let max = frames(rate, 1400).max(min);
        let peak = samples
            .chunks(frames(rate, 40))
            .map(|s| power(s).iter().sum::<f32>())
            .fold(0f32, f32::max);
        Some(Self {
            samples,
            rate,
            half,
            period,
            min,
            max,
            channel,
            peak,
        })
    }

    fn anchor(&self, index: usize) -> usize {
        let window = &self.samples[index - self.half..=index + self.half];
        let mono = window.iter().map(|f| f[self.channel]).collect::<Vec<_>>();
        let t = snap_samples_to_zero_crossing(
            &mono,
            None,
            self.rate,
            self.half as f32 / self.rate as f32,
            (self.period * 0.55).ceil() as usize,
        );
        index - self.half + (t * self.rate as f32).round() as usize
    }

    // Compare surrounding audio, not only a single pair of samples. Both
    // windows straddle the splice, so the slope and local phase matter too.
    fn mismatch(&self, a: usize, b: usize, step: usize) -> f32 {
        let mut error = 0.;
        let mut total = 0.;
        for i in (0..2 * self.half).step_by(step) {
            let x = self.samples[a - self.half + i];
            let y = self.samples[b - self.half + i];
            error += distance(x, y);
            total += energy(x) + energy(y);
        }
        if total <= 1e-20 {
            return f32::INFINITY;
        }
        error / total
    }
    fn nearest_end(&self, a: usize, target: usize) -> usize {
        let radius = (self.period / 2.).ceil() as usize;
        let mut stride = (radius / 12).max(1);
        let mut best = target;
        let spacing = (self.half / 32).max(1);
        let mut score = self.mismatch(a, best, spacing);
        let mut span = radius;
        loop {
            let first = target.saturating_sub(radius).max(best.saturating_sub(span));
            let last = (target + radius).min(best + span);
            for b in (first..=last).step_by(stride) {
                let candidate = self.mismatch(a, b, spacing);
                if candidate < score {
                    best = b;
                    score = candidate;
                }
            }
            if stride == 1 {
                break;
            }
            span = stride;
            stride = (stride / 4).max(1);
        }
        best
    }
    fn score(&self, a: usize, b: usize) -> Option<f32> {
        let cost = self.mismatch(a, b, 1);
        if cost > 0.025 {
            return None;
        }
        let level = power(&self.samples[a - self.half..a + self.half])
            .iter()
            .sum::<f32>();
        if level < self.peak * 0.005 {
            return None;
        }
        let mut seam = 0f32;
        for i in a - 2..=a + 2 {
            seam = seam.max(distance(self.samples[i], self.samples[i + (b - a)]));
        }
        if seam > 0.06 * level {
            return None;
        }
        if !self.steady(a, b) {
            return None;
        }
        let duration = (b - a) as f32 / self.max as f32;
        Some(cost + seam / level * 0.25 + 0.003 * (1. - duration))
    }
    fn steady(&self, a: usize, b: usize) -> bool {
        // Reject fading percussion, gaps and repeated attacks inside a loop.
        let width = frames(self.rate, 40).max(self.period.round() as usize);
        let mut min = f32::INFINITY;
        let mut max = 0f32;
        for window in self.samples[a..b].chunks_exact(width) {
            let mean = power(window);
            let level = mean[0] + mean[1];
            min = min.min(level);
            max = max.max(level);
        }
        min > 0. && max < min * 2.51
    }
}

pub(super) fn find(samples: &[Frame], rate: u32, key: u8) -> Option<(usize, usize)> {
    let s = Search::new(samples, rate, key)?;
    let first = frames(rate, 70).max(2 * s.half);
    let last = samples
        .len()
        .checked_sub(frames(rate, 45).max(2 * s.half))?;
    let span = last.checked_sub(first + s.min + 2 * s.half)?;
    let mut best = None;
    let mut score = f32::INFINITY;
    // Bound the search independently of the duration of a held note.
    for i in 0..=12 {
        let a = s.anchor(first + i * span / 12);
        let limit = s.max.min(last - a);
        for j in 0..=9 {
            let target = s.min + j * (limit - s.min) / 9;
            let cycles = (target as f32 / s.period).round();
            let b = s.nearest_end(a, a + (cycles * s.period).round() as usize);
            if b - a >= s.min
                && let Some(value) = s.score(a, b)
                && value < score
            {
                score = value;
                best = Some((a, b));
            }
        }
    }
    best
}
