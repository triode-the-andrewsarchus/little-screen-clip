//! Fuse relative radiance on the reference frame's oriented pixel grid.

use super::super::{align, raster::preview_size};
use image::{GrayImage, Rgb, Rgb32FImage};
use little_clip_core::raw_image::BracketFrame;
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) const LIMIT: usize = 6;
pub(super) const RECOVERED: u8 = 1;
pub(super) const MOTION: u8 = 2;
pub(super) const CLIPPED: u8 = 4;
pub(super) const DARK: u8 = 8;
const NOISE: f32 = 0.002;

pub(super) struct Merged {
    pub rgb: Rgb32FImage,
    pub flags: GrayImage,
    pub offsets: Vec<[f64; 2]>,
    pub scale: f64,
}

pub(super) fn run(
    frames: &[BracketFrame],
    seconds: &[f64],
    reference: usize,
    register: bool,
    cancel: &AtomicBool,
) -> Result<Merged, String> {
    let raw = &frames[reference];
    let (w, h) = raw.camera_rgb.dimensions();
    let mut sorted = seconds.to_vec();
    sorted.sort_by(f64::total_cmp);
    let scale = sorted[sorted.len() / 2];
    let gains = seconds
        .iter()
        .map(|t| (t / scale) as f32)
        .collect::<Vec<_>>();
    let offsets = if register && frames.len() > 1 {
        alignment(frames, &gains, reference, cancel)
    } else {
        vec![[0.; 2]; frames.len()]
    };
    let exposures = frames
        .iter()
        .zip(&gains)
        .zip(&offsets)
        .map(|((frame, &gain), &offset)| Exposure {
            frame,
            gain,
            offset,
        })
        .collect::<Vec<_>>();
    let mut rgb = Rgb32FImage::new(w, h);
    let mut flags = GrayImage::new(w, h);
    rgb.par_chunks_exact_mut(w as usize * 3)
        .zip(flags.par_chunks_exact_mut(w as usize))
        .enumerate()
        .try_for_each(|(y, (row, mask))| {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".to_owned());
            }
            for (x, (out, flag)) in row.as_chunks_mut::<3>().0.iter_mut().zip(mask).enumerate() {
                let mut readings = [None; LIMIT];
                for (reading, exposure) in readings.iter_mut().zip(&exposures) {
                    *reading = exposure.at(x as f64, y as f64);
                }
                let (camera, status) = fuse(&readings[..exposures.len()], reference);
                for (dest, coefficients) in out.iter_mut().zip(raw.to_rgb) {
                    *dest = coefficients
                        .iter()
                        .zip(camera)
                        .map(|(m, v)| m * v)
                        .sum::<f32>()
                        .max(0.);
                }
                *flag = status;
            }
            Ok(())
        })?;
    Ok(Merged {
        rgb,
        flags,
        offsets,
        scale,
    })
}

struct Exposure<'a> {
    frame: &'a BracketFrame,
    gain: f32,
    offset: [f64; 2],
}

#[derive(Clone, Copy)]
struct Reading {
    rgb: [f32; 3],
    gain: f32,
    clipped: bool,
}
impl Reading {
    fn radiance(self) -> [f32; 3] {
        self.rgb.map(|v| v / self.gain)
    }

    fn peak(self) -> f32 {
        self.rgb.into_iter().fold(0., f32::max)
    }

    fn weight(self) -> f32 {
        // Longer measurements carry more information in the shot-noise
        // limit. Taper continuously near sensor white before the hard mask.
        self.gain * ((0.99 - self.peak()) / 0.14).clamp(0.02, 1.)
    }
}

impl Exposure<'_> {
    fn at(&self, x: f64, y: f64) -> Option<Reading> {
        let x = x + self.offset[0];
        let y = y + self.offset[1];
        let (w, h) = self.frame.camera_rgb.dimensions();
        if x < 0. || y < 0. || x > f64::from(w - 1) || y > f64::from(h - 1) {
            return None;
        }
        let (a, b, u, v) = (x as u32, y as u32, x.fract(), y.fract());
        if u == 0. && v == 0. {
            return Some(Reading {
                rgb: self.frame.camera_rgb[(a, b)].0,
                gain: self.gain,
                clipped: self.frame.saturated[(a, b)].0[0] != 0,
            });
        }
        let mut rgb = [0.; 3];
        let mut clipped = false;
        for (j, wy) in [(b, 1. - v), (b + 1, v)] {
            for (i, wx) in [(a, 1. - u), (a + 1, u)] {
                let weight = (wx * wy) as f32;
                if weight > 0. {
                    let pixel = self.frame.camera_rgb[(i, j)].0;
                    for (out, v) in rgb.iter_mut().zip(pixel) {
                        *out += weight * v;
                    }
                    clipped |= self.frame.saturated[(i, j)].0[0] != 0;
                }
            }
        }
        Some(Reading {
            rgb,
            gain: self.gain,
            clipped,
        })
    }
}

fn disagree(a: Reading, b: Reading) -> bool {
    match (a.clipped, b.clipped) {
        (true, true) => false,
        (true, false) => b.peak() > NOISE * 4. && b.peak() * a.gain / b.gain < 0.62,
        (false, true) => disagree(b, a),
        (false, false) => a.radiance().into_iter().zip(b.radiance()).any(|(x, y)| {
            (x - y).abs() > 0.23 * x.max(y) + NOISE * 2. * (a.gain.recip() + b.gain.recip())
        }),
    }
}

fn fuse(readings: &[Option<Reading>], reference: usize) -> ([f32; 3], u8) {
    let base = readings[reference].expect("the reference maps to itself");
    let usable = || readings.iter().flatten().copied().filter(|r| !r.clipped);
    let best = usable().max_by(|a, b| a.weight().total_cmp(&b.weight()));
    let Some(best) = best else {
        let shortest = readings
            .iter()
            .flatten()
            .min_by(|a, b| a.gain.total_cmp(&b.gain));
        return (shortest.copied().unwrap_or(base).radiance(), CLIPPED);
    };
    if disagree(base, best) || usable().any(|r| disagree(if base.clipped { best } else { base }, r))
    {
        let flags = MOTION | if base.clipped { CLIPPED } else { 0 };
        return (base.radiance(), flags);
    }
    let mut rgb = [0.; 3];
    let mut sum = 0.;
    for r in usable() {
        let weight = r.weight();
        sum += weight;
        for (out, v) in rgb.iter_mut().zip(r.radiance()) {
            *out += v * weight;
        }
    }
    let flags =
        if base.clipped { RECOVERED } else { 0 } | if best.peak() < NOISE * 4. { DARK } else { 0 };
    (rgb.map(|v| v / sum), flags)
}

fn alignment(
    frames: &[BracketFrame],
    gains: &[f32],
    reference: usize,
    cancel: &AtomicBool,
) -> Vec<[f64; 2]> {
    let (w, h) = frames[reference].camera_rgb.dimensions();
    let [pw, ph] = preview_size([w, h]);
    let small = frames
        .iter()
        .zip(gains)
        .map(|(f, &gain)| {
            let thumb = image::imageops::resize(
                &f.camera_rgb,
                pw,
                ph,
                image::imageops::FilterType::Triangle,
            );
            // The matcher uses gradients. Exposure-normalize their contrast
            // and lift shadows to keep edges visible across a wide bracket.
            Rgb32FImage::from_fn(pw, ph, |x, y| {
                Rgb(thumb[(x, y)].0.map(|v| (v / gain).sqrt()))
            })
        })
        .collect::<Vec<_>>();
    let mut order: Vec<_> = (0..frames.len()).collect();
    order.swap(0, reference);
    let previews = order.iter().map(|&i| &small[i]).collect::<Vec<_>>();
    let poses = align::register(&previews, false, cancel);
    let base = Exposure {
        frame: &frames[reference],
        gain: gains[reference],
        offset: [0.; 2],
    };
    let mut result = vec![[0.; 2]; frames.len()];
    for (&index, pose) in order.iter().zip(poses).skip(1) {
        let seed = [
            pose.offset[0] * f64::from(w) / f64::from(pw),
            pose.offset[1] * f64::from(h) / f64::from(ph),
        ];
        let target = Exposure {
            frame: &frames[index],
            gain: gains[index],
            offset: [0.; 2],
        };
        result[index] = refine_shift(&base, target, seed);
    }
    result
}

fn refine_shift(base: &Exposure<'_>, mut target: Exposure<'_>, seed: [f64; 2]) -> [f64; 2] {
    let (w, h) = base.frame.camera_rgb.dimensions();
    let stride = (w.max(h) / 90).max(1) as usize;
    let samples = (0..h)
        .step_by(stride)
        .flat_map(|y| {
            (0..w).step_by(stride).filter_map(move |x| {
                let reading = base.at(f64::from(x), f64::from(y))?;
                (!reading.clipped && reading.peak() >= 0.02).then_some((
                    f64::from(x),
                    f64::from(y),
                    reading.peak() / reading.gain,
                ))
            })
        })
        .collect::<Vec<_>>();
    let score = |exposure: &Exposure<'_>| {
        let mut count = 0;
        let mut loss = 0.;
        for &(x, y, radiance) in &samples {
            if let Some(r) = exposure
                .at(x, y)
                .filter(|r| !r.clipped && r.peak() >= NOISE)
            {
                loss += ((r.peak() / r.gain / radiance).ln().abs()).min(0.4);
                count += 1;
            }
        }
        if count < 32 {
            f32::INFINITY
        } else {
            loss / count as f32
        }
    };
    let baseline = score(&target);
    target.offset = seed;
    let mut best = score(&target);
    // Refine preview translations on native pixels. Accept a shift only
    // when it materially improves agreement in unsaturated overlap.
    for step in [2., 1., 0.5, 0.25] {
        let start = target.offset;
        for [dx, dy] in [[-1., 0.], [1., 0.], [0., -1.], [0., 1.]] {
            let trial = Exposure {
                offset: [start[0] + dx * step, start[1] + dy * step],
                ..target
            };
            let cost = score(&trial);
            if cost < best {
                target = trial;
                best = cost;
            }
        }
    }
    if best + 0.004 < baseline {
        target.offset
    } else {
        [0.; 2]
    }
}

#[cfg(test)]
mod tests;
