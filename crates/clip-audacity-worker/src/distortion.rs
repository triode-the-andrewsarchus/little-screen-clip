// SPDX-License-Identifier: GPL-3.0-only
//
// Adapted to Rust for Little Screen Clip on 2027-01-02 from Steve Daulton's
// DistortionBase.cpp and DistortionBase.h (Audacity, GPL-2.0-or-later).
// https://github.com/audacity/audacity/tree/Audacity-3.7.9/libraries/lib-builtin-effects
// https://github.com/audacity/audacity/tree/Audacity-4.0.2/au3/libraries/au3-builtin-effects

use std::collections::VecDeque;
use std::f64::consts::{FRAC_PI_2, PI};

use crate::parameters::{Parameters, boolean, number, text};

const STEPS: usize = 1024;

pub(crate) struct Distortion {
    mono: bool,
    curve: Curve,
    dc: Option<DcBlock>,
}

impl Distortion {
    pub(crate) fn new(
        params: &Parameters,
        rate: u32,
        channels: usize,
        version: u8,
    ) -> Result<Self, String> {
        if !matches!((rate, channels, version), (1000..=768_000, 1 | 2, 3 | 4)) {
            return Err("Unsupported Audacity Distortion format".into());
        }
        let dc = boolean(params, "DC_Block", false)?.then(|| {
            let size = rate as usize / 20;
            DcBlock {
                size,
                recent: VecDeque::with_capacity(size + 1),
                total: [0.; 2],
            }
        });
        Ok(Self {
            mono: channels == 1,
            curve: Curve::new(&Settings::read(params)?)?,
            dc,
        })
    }

    pub(crate) fn process(&mut self, data: &mut [[f32; 2]]) {
        for frame in data {
            let left = self.curve.sample(frame[0]);
            let right = if self.mono {
                left
            } else {
                self.curve.sample(frame[1])
            };
            *frame = [left, right];
            if let Some(dc) = &mut self.dc {
                dc.process(frame);
            }
        }
    }
}

struct Settings<'a> {
    mode: &'a str,
    threshold: f64,
    floor: f64,
    first: f64,
    second: f64,
    repeats: usize,
}

impl<'a> Settings<'a> {
    fn read(params: &'a Parameters) -> Result<Self, String> {
        let repeats = number(params, "Repeats", 1.0_f64, 0.0..=5.0)?;
        if repeats.fract() != 0. {
            return Err("Distortion Repeats must be an integer".into());
        }
        Ok(Self {
            mode: text(params, "Type").unwrap_or("Hard Clipping"),
            threshold: 10_f64.powf(number(params, "Threshold_dB", -6., -100.0..=0.)? / 20.),
            floor: 10_f64.powf(number(params, "Noise_Floor", -70., -80.0..=-20.)? / 20.),
            first: number(params, "Parameter_1", 50., 0.0..=100.)?,
            second: number(params, "Parameter_2", 50., 0.0..=100.)?,
            repeats: repeats as usize,
        })
    }
}

struct Curve {
    table: Box<[f64]>,
    drive: f64,
    wet: f64,
    residual: f64,
}

impl Curve {
    fn new(s: &Settings<'_>) -> Result<Self, String> {
        let p1 = s.first / 100.;
        let p2 = s.second / 100.;
        let threshold = s.threshold;
        let hard_clip = |x: f64| x.clamp(-threshold, threshold);
        let mut drive = 1.;
        let mut wet = p2;
        let mut residual = 0.;
        let table = match s.mode {
            "Hard Clipping" => {
                drive += p1;
                wet = (1. - p2) + (1. / threshold) * p2;
                tabulate(hard_clip)
            }
            "Soft Clipping" => {
                let ratio = 2_f64.powf(7. * s.first / 100.);
                let log = |x: f64| {
                    let y = threshold + ((ratio * (threshold - x)).exp() - 1.) / -ratio;
                    f64::from(y as f32)
                };
                wet = (1. - p2) + (1. / log(1.)) * p2;
                symmetric(|x| if x < threshold { x } else { log(x) })
            }
            "Soft Overdrive" => sine_table(s.first, |x| (x * FRAC_PI_2).sin()),
            "Medium Overdrive" => {
                let amount = 10_f64.powf(-s.first / 20.).min(0.999);
                let scale = -1. / (1. - amount);
                symmetric(|x| scale * ((x * amount.ln()).exp() - 1.))
            }
            "Hard Overdrive" => {
                let scale = (1. + s.first).ln();
                symmetric(|x| {
                    if scale == 0. {
                        x
                    } else {
                        (1. + s.first * x).ln() / scale
                    }
                })
            }
            "Cubic Curve (odd harmonics)" => cubic_table(s.first, s.repeats),
            "Even Harmonics" => {
                wet = 1.;
                let c = s.second.max(0.001) / 10.;
                tabulate(|x| (1. - p1) * x - x * (-p1 / c.tanh()) * (c * x).tanh())
            }
            "Expand and Compress" => {
                sine_table(s.first, |x| (1. + (x * PI - FRAC_PI_2).sin()) / 2.)
            }
            "Leveller" => {
                wet = 1.;
                leveller(s.floor, s.repeats, p1)
            }
            "Rectifier Distortion" => {
                wet = 1.;
                tabulate(|x| if x < 0. { -x * (s.first / 50. - 1.) } else { x })
            }
            "Hard Limiter 1413" => {
                wet = p1 - p2;
                residual = p2;
                tabulate(hard_clip)
            }
            _ => return Err("Unknown Audacity Distortion type".into()),
        };
        Ok(Self {
            table,
            drive,
            wet,
            residual,
        })
    }

    fn sample(&self, input: f32) -> f32 {
        // Audacity rounds both the driven input and the interpolated output
        // to float, but retains a double precision table and mix.
        let sample = (f64::from(input) * self.drive) as f32;
        let index = ((sample * STEPS as f32).floor() + STEPS as f32)
            .clamp(0., (2 * STEPS - 1) as f32) as usize;
        let offset = ((1. + sample) * STEPS as f32 - index as f32).clamp(0., 1.);
        let a = self.table[index];
        let b = self.table[index + 1];
        let shaped = (a + (b - a) * f64::from(offset)) as f32;
        let wet = f64::from(shaped) * self.wet;
        if self.residual == 0. {
            wet as f32
        } else {
            (wet + f64::from(input) * self.residual) as f32
        }
    }
}

fn tabulate(mut f: impl FnMut(f64) -> f64) -> Box<[f64]> {
    (0..=2 * STEPS)
        .map(|i| f(i as f64 / STEPS as f64 - 1.))
        .collect()
}

fn symmetric(f: impl Fn(f64) -> f64) -> Box<[f64]> {
    let mut table = vec![0.; 2 * STEPS + 1].into_boxed_slice();
    for n in 0..=STEPS {
        let y = f(n as f64 / STEPS as f64);
        table[STEPS - n] = -y;
        table[STEPS + n] = y;
    }
    table
}

fn sine_table(amount: f64, shape: impl Fn(f64) -> f64) -> Box<[f64]> {
    let iterations = amount / 20.;
    symmetric(|mut x| {
        for _ in 0..iterations as usize {
            x = shape(x);
        }
        x + (shape(x) - x) * iterations.fract()
    })
}

fn cubic_table(drive: f64, repeats: usize) -> Box<[f64]> {
    let amount = drive * 3_f64.sqrt() / 100.;
    let cubic = |x: f64| x - x.powf(3.) / 3.;
    let gain = 1. / cubic(amount.min(1.));
    if !gain.is_finite() {
        return tabulate(|x| x);
    }
    // The accumulated rounding on the negative half also affects the origin.
    let mut x = -amount;
    tabulate(|_| {
        let mut y = gain * cubic(x);
        for _ in 0..repeats {
            y = gain * cubic(y * amount);
        }
        x += amount / STEPS as f64;
        y
    })
}

fn leveller(floor: f64, repeats: usize, fraction: f64) -> Box<[f64]> {
    let factors = [0.8, 1., 1.2, 1.2, 1., 0.8];
    let limits = [0.0001, floor, 0.1, 0.3, 0.5];
    let mut offsets = [0.; 6];
    for (i, limit) in limits.iter().enumerate() {
        offsets[i + 1] = offsets[i] + limit * (factors[i] - factors[i + 1]);
    }
    let segment = |x| limits.partition_point(|&limit| x >= limit);
    symmetric(|mut x| {
        for _ in 0..repeats {
            let i = segment(x);
            x = x * factors[i] + offsets[i];
        }
        if fraction > 0.001 {
            let i = segment(x);
            x += fraction * (x * (factors[i] - 1.) + offsets[i]);
        }
        x
    })
}

struct DcBlock {
    size: usize,
    recent: VecDeque<[f32; 2]>,
    total: [f64; 2],
}

impl DcBlock {
    fn process(&mut self, frame: &mut [f32; 2]) {
        self.recent.push_back(*frame);
        let mut old = [0.; 2];
        if self.recent.len() > self.size {
            old = self.recent.pop_front().unwrap_or_default();
        }
        for i in 0..2 {
            let input = f64::from(frame[i]);
            self.total[i] += input;
            self.total[i] -= f64::from(old[i]);
            frame[i] = (input - self.total[i] / self.recent.len() as f64) as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_modes_match_the_upstream_distortion_tables() {
        // DistortionBase::InstanceProcess from both 3.7.9 and 4.0.2, for
        // off-grid samples and one over full scale to exercise residual mix.
        let mut params = Parameters::from([
            ("Threshold_dB".into(), "-10".into()),
            ("Noise_Floor".into(), "-55,4".into()),
            ("Parameter_1".into(), "99.9".into()),
            ("Parameter_2".into(), "82".into()),
            ("Repeats".into(), "2".into()),
        ]);
        for (mode, expected) in [
            ("Hard Clipping", [0.876921, -0.876921, 0.876921]),
            ("Soft Clipping", [0.8783341, -0.87832624, 0.8783341]),
            ("Soft Overdrive", [0.82, -0.81995285, 0.82]),
            ("Medium Overdrive", [0.8193753, -0.80943483, 0.82]),
            ("Hard Overdrive", [0.7369944, -0.6501201, 0.82]),
            (
                "Cubic Curve (odd harmonics)",
                [0.112835415, -0.8051949, 0.028654212],
            ),
            ("Even Harmonics", [0.62305474, 0.37601888, 1.]),
            ("Expand and Compress", [0.81773067, -0.0024794536, 0.82]),
            ("Leveller", [0.70852727, -0.55716145, 0.90154827]),
            ("Rectifier Distortion", [0.62310004, 0.37754342, 1.]),
            ("Hard Limiter 1413", [0.5675468, -0.36681077, 1.0734048]),
        ] {
            params.insert("Type".into(), mode.into());
            let mut processor = Distortion::new(&params, 44100, 1, 3).unwrap();
            let mut samples = [[0.6231, 0.], [-0.3783, 0.], [1.24, 0.]];
            processor.process(&mut samples);
            for ([left, right], reference) in samples.into_iter().zip(expected) {
                assert_eq!(left, right);
                assert!((left - reference).abs() < 1e-7, "{mode} produced {left}");
            }
        }
    }

    #[test]
    fn dc_block_tracks_channels_independently_across_blocks() {
        let params = Parameters::from([
            ("Type".into(), "Rectifier Distortion".into()),
            ("DC_Block".into(), "1".into()),
            ("Parameter_1".into(), "100".into()),
        ]);
        let mut processor = Distortion::new(&params, 1000, 2, 4).unwrap();
        let mut start = [[-1., 0.5], [0., 0.5]];
        processor.process(&mut start);
        assert_eq!(start, [[0.; 2], [-0.5, 0.]]);
        let mut tail = [[0., 0.5]; 49];
        processor.process(&mut tail);
        assert_eq!(tail[47], [-0.02, 0.]);
        assert_eq!(tail[48], [0.; 2]);
    }

    #[test]
    fn reject_invalid_parameters_and_unbounded_filter_sizes() {
        for (name, value) in [
            ("Type", "Invalid"),
            ("DC_Block", "3"),
            ("Parameter_1", "NaN"),
            ("Threshold_dB", "1e10"),
            ("Repeats", "1.5"),
            ("Repeats", "6"),
        ] {
            let params = Parameters::from([(name.into(), value.into())]);
            assert!(Distortion::new(&params, 44100, 2, 3).is_err());
        }
        assert!(Distortion::new(&Parameters::new(), u32::MAX, 2, 4).is_err());
    }
}
