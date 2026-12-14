//! Offline sample bounds, conservative sustain loops and optional trained noise reduction.
//! All indices count stereo frames, with exclusive end points.
mod loops;
mod spectral;
#[cfg(test)]
mod tests;

type Frame = [f32; 2];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Analysis {
    pub start: usize,
    pub end: usize,
    pub sustain: Option<(usize, usize)>,
}

fn frames(rate: u32, millis: u32) -> usize {
    ((u64::from(rate) * u64::from(millis)).div_ceil(1000) as usize).max(1)
}

fn validate(samples: &[Frame], rate: u32, noise: &[Frame]) -> Result<(), String> {
    if !(1000..=768000).contains(&rate) {
        return Err("Unsupported audio sample rate.".into());
    }
    if samples
        .iter()
        .chain(noise)
        .flatten()
        .any(|s| !s.is_finite())
    {
        return Err("Recording or noise profile contains invalid audio.".into());
    }
    Ok(())
}

fn power(block: &[Frame]) -> Frame {
    let mut sum = [0_f64; 2];
    for frame in block {
        for (v, x) in sum.iter_mut().zip(frame) {
            *v += f64::from(*x).powi(2);
        }
    }
    sum.map(|v| (v / block.len().max(1) as f64) as f32)
}

#[derive(Clone, Copy)]
struct Threshold(Frame);

impl Threshold {
    fn new(noise: Frame, ratio: f32, minimum: f32) -> Self {
        Self(noise.map(|n| (n * ratio).max(minimum)))
    }

    fn exceeded(self, levels: Frame) -> bool {
        levels[0] > self.0[0] || levels[1] > self.0[1]
    }
}

/// Streaming, allocation-free after construction. Sensitivity is an absolute
/// per-channel RMS threshold in dBFS, raised when the training floor requires it.
pub(super) struct Gate {
    open: Threshold,
    close: Threshold,
    energy: Frame,
    count: usize,
    window: usize,
    hold: usize,
    quiet: usize,
    started: bool,
}

impl Gate {
    pub(super) fn new(rate: u32, noise: &[Frame], sensitivity_db: f32, release_ms: u32) -> Self {
        let floor = power(noise);
        let absolute = 10f32.powf(sensitivity_db.clamp(-120., 0.) / 10.);
        Self {
            open: Threshold::new(floor, 6.31, absolute),
            close: Threshold::new(floor, 2.51, absolute * 0.25),
            energy: [0.; 2],
            count: 0,
            window: frames(rate, 4),
            hold: frames(rate, release_ms),
            quiet: 0,
            started: false,
        }
    }

    pub(super) fn push(&mut self, frame: Frame) {
        for (sum, x) in self.energy.iter_mut().zip(frame) {
            *sum += x * x;
        }
        self.count += 1;
        if self.count < self.window {
            return;
        }
        let levels = self.energy.map(|e| e / self.count as f32);
        self.energy = [0.; 2];
        self.count = 0;
        if !self.started {
            self.started = self.open.exceeded(levels);
        } else if self.close.exceeded(levels) {
            self.quiet = 0;
        } else {
            self.quiet = self.quiet.saturating_add(self.window);
        }
    }

    pub(super) fn started(&self) -> bool {
        self.started
    }
    pub(super) fn finished(&self) -> bool {
        self.started && self.quiet >= self.hold
    }
}

/// The recorder keeps pre-roll and normally leaves a quiet tail. Only infer
/// an untrained floor when *both* ends are much quieter than the note.
fn ambient(levels: &[Frame], peak: f32) -> Frame {
    const BLOCKS: usize = 16;
    if levels.len() < BLOCKS * 3 {
        return [0.; 2];
    }
    std::array::from_fn(|channel| {
        let median = |slice: &[Frame]| {
            let mut values: [f32; BLOCKS] = std::array::from_fn(|i| slice[i][channel]);
            values.select_nth_unstable_by(BLOCKS / 2, f32::total_cmp);
            values[BLOCKS / 2]
        };
        let lead = median(levels);
        let tail = median(&levels[levels.len() - BLOCKS..]);
        if lead.max(tail) < peak * 0.01 {
            lead.min(tail)
        } else {
            0.
        }
    })
}

/// Find activity in both channels without cancelling opposite-polarity signals.
/// The gate may have been armed before capture, so estimate fresh bounds on the
/// whole take, including pre-roll. Keep the decay rather than only the sustain.
pub(super) fn analyze(
    samples: &[Frame],
    rate: u32,
    key: u8,
    noise: &[Frame],
) -> Result<Analysis, String> {
    validate(samples, rate, noise)?;
    let window = frames(rate, 4);
    let levels = samples.chunks(window).map(power).collect::<Vec<_>>();
    let peak = levels.iter().flatten().copied().fold(0_f32, f32::max);
    let floor = if noise.is_empty() {
        ambient(&levels, peak)
    } else {
        power(noise)
    };
    let attack = Threshold::new(floor, 4., (peak * 1e-5).max(1e-12));
    let release = Threshold::new(floor, 2.51, (peak * 1e-7).max(1e-13));
    let first = levels
        .iter()
        .position(|&p| attack.exceeded(p))
        .ok_or("No note above the noise floor.")?;
    let last = levels
        .iter()
        .rposition(|&p| release.exceeded(p))
        .unwrap_or(first);
    let start = (first * window).saturating_sub(frames(rate, 3));
    let end = ((last + 1) * window + frames(rate, 8)).min(samples.len());
    let sustain = loops::find(&samples[start..end], rate, key).map(|(a, b)| (a + start, b + start));
    Ok(Analysis {
        start,
        end,
        sustain,
    })
}

/// Empty profiles and zero strength are bit-exact bypasses.
pub(super) fn denoise(
    samples: &[Frame],
    rate: u32,
    noise: &[Frame],
    strength: f32,
) -> Result<Vec<Frame>, String> {
    validate(samples, rate, noise)?;
    if !strength.is_finite() {
        return Err("Noise reduction strength must be finite.".into());
    }
    if samples.is_empty() || strength <= 0. || noise.iter().flatten().all(|x| *x == 0.) {
        return Ok(samples.to_vec());
    }
    spectral::reduce(samples, rate, noise, strength.min(1.))
}
