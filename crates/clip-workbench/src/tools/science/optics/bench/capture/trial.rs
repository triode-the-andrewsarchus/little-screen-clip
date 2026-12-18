//! A virtual polarimeter exercises the entire camera fitting pipeline. Only
//! the forward pass knows the original state. The inverse gets floating
//! linear readings with optional white sensor noise, black and clipping.
use super::{
    super::{imaging, plate::Progress},
    Capture, Context, Native, Options, Request, Shot, Shots, Ui,
    input::Recording,
    raster::preview_size,
    solve::{Map, Pixel},
};
use clip_optics::polarimetry::Analyzer;
use image::Rgb32FImage;
use rand::{SeedableRng, rngs::SmallRng};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

mod controls;
pub(super) use controls::Settings;
#[cfg(test)]
mod tests;

const CHART: [u32; 2] = [640, 384];

/// The wheel samples all pure states. Its azimuth is the linear axis.
/// The adjacent step chart uses unpolarized, +Q, +U and +V patches.
fn chart(index: usize) -> Pixel {
    let x = index % CHART[0] as usize;
    let y = index / CHART[0] as usize;
    let (i, [q, u, v]) = if x < 384 {
        let (dx, dy) = (x as f32 - 191.5, y as f32 - 191.5);
        let r = dx.hypot(dy) / 180.;
        if r > 1. {
            (0.05, [0.; 3])
        } else {
            let (s, c) = (2. * dy.atan2(dx)).sin_cos();
            let (l, v) = (std::f32::consts::PI * r).sin_cos();
            (1., [l * c, l * s, v])
        }
    } else {
        let level = [0.04, 0.1, 0.25, 0.625, 1.55, 3.8][y / 64];
        (
            level,
            std::array::from_fn(|k| f32::from((x - 384) / 64 == k + 1)),
        )
    };
    let i = if x < 384 {
        [i; 3]
    } else {
        [i, 0.8 * i, 0.6 * i]
    };
    Pixel {
        i,
        q: i.map(|z| z * q),
        u: i.map(|z| z * u),
        v: i.map(|z| z * v),
        confidence: 1.,
    }
}

pub(super) struct Trial {
    target: Option<Arc<Map>>,
    options: Options,
    seed: u32,
}

struct Incident {
    size: [u32; 2],
    pixels: Arc<[Pixel]>,
    pitch_um: f64,
}

impl Incident {
    fn sample(target: Option<&Map>, cancel: &AtomicBool) -> Result<Self, String> {
        let Some(map) = target else {
            return Ok(Self {
                size: CHART,
                pixels: (0..(CHART[0] * CHART[1]) as usize).map(chart).collect(),
                pitch_um: 5.,
            });
        };
        let size = preview_size(map.size);
        let pixels = map.camera_samples(size, false, cancel).ok_or("Cancelled")?;
        // Retain the physical height on the new source grid if known.
        let pitch =
            map.pitch_mm.unwrap_or(0.) * 1000. * f64::from(map.size[1]) / f64::from(size[1]);
        Ok(Self {
            size,
            pixels: Arc::from(pixels.as_ref()),
            pitch_um: if pitch <= 10000. { pitch } else { 0. },
        })
    }

    fn expose(
        &self,
        analyzer: Analyzer,
        o: &Options,
        seed: u64,
        cancel: &AtomicBool,
    ) -> Result<Native, String> {
        let [w, h] = self.size;
        let mut image = Rgb32FImage::new(w, h);
        let rows = [0, 1, 2].map(|c| analyzer.response(c));
        let stride = 8 * w as usize;
        let white = o.white as f32;
        // Round the hard stop upwards to survive the fitter's f64 threshold.
        let ceiling = if f64::from(white) < o.white {
            white.next_up()
        } else {
            white
        };
        clip_optics::try_tiles(
            image.as_mut().chunks_mut(3 * stride).enumerate(),
            |(block, dst)| {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".to_string());
                }
                let mut rng = SmallRng::seed_from_u64(seed | block as u64);
                for (k, rgb) in dst.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                    let p = &self.pixels[block * stride + k];
                    for (c, out) in rgb.iter_mut().enumerate() {
                        let state = p.state(Some(c));
                        let signal: f64 = rows[c].iter().zip(state).map(|(a, b)| a * b).sum();
                        let noise = if o.noise > 0. {
                            imaging::gaussian(&mut rng) * o.noise * analyzer.noise_scale[c]
                        } else {
                            0.
                        };
                        let value = signal + analyzer.black[c] + noise;
                        *out = if value >= o.white {
                            ceiling
                        } else {
                            (value.max(0.) as f32).min(ceiling.next_down())
                        };
                    }
                }
                Ok(())
            },
        )?;
        Ok(Native::Float(Arc::new(image)))
    }
}

impl Trial {
    pub(super) fn run(
        self,
        ctx: &Context,
        cancel: &AtomicBool,
        progress: &Progress,
    ) -> Result<(Shots, Options), String> {
        let source = Incident::sample(self.target.as_deref(), cancel)?;
        let options = Options {
            pitch_um: source.pitch_um,
            ..self.options
        };
        if !options.valid() {
            return Err("Check the virtual instrument's exposure and calibration limits.".into());
        }
        let mut shots = Vec::with_capacity(options.count);
        progress.begin("Simulating analyzer readings", options.count);
        for (i, a) in options.instrument().into_iter().enumerate() {
            let seed = (u64::from(self.seed) << 32) | ((i as u64) << 16);
            let native = source.expose(a, &options, seed, cancel)?;
            let name = format!("Virtual {} · {:.1}° · {:.3}×", i + 1, a.angle, a.exposure);
            let recording = Recording::Virtual(Some(source.pixels.clone()));
            shots.push(Some(Shot::prepare(ctx, name, native, recording, cancel)?));
            progress.advance();
        }
        Ok((shots, options))
    }
}
