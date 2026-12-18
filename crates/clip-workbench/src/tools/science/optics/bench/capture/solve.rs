//! Calibrated RGB polarimetry, computed in tiles with cached per-channel fits.
//! Photographic samples and their metadata remain linear until display.
mod map;
mod motion;
use super::{
    align::{self, Pose, Transform},
    raster::{Frame, Preview, Reading},
};
use clip_optics::{
    archive::Origin,
    polarimetry::{
        MAX_EXPOSURES,
        capture::{Calibration, ChannelFit},
    },
};
#[cfg(test)]
use image::Rgb32FImage;
pub use map::{Map, Pixel, View};
use std::sync::atomic::{AtomicBool, Ordering};

pub type Color = [f32; 3];
pub fn luma([r, g, b]: Color) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub use clip_optics::polarimetry::capture::Options;

/// Clipped and dark flags use individual R, G, B bits. Residual is the
/// unprojected sensor RMS. Consistency is meaningful only with redundancy.
#[derive(Clone, Copy, Default)]
pub struct Quality {
    pub residual: Color,
    pub consistency: [u8; 3],
    pub confidence: [u8; 3],
    pub clipped: u8,
    pub recovered: u8,
    pub exact: u8,
    pub dark: u8,
    pub nonphysical: u8,
}

#[derive(Clone)]
pub struct Registration {
    pub poses: Vec<Pose>,
    pub maps: Vec<Transform>,
    pub start: [u32; 2],
    pub size: [u32; 2],
    pub gain: Vec<f32>,
    pub original: [u32; 2],
    pub working: [u32; 2],
    pub calibration: std::sync::Arc<Calibration>,
    comparison: Option<std::sync::Arc<motion::Comparison>>,
}

impl Registration {
    pub(super) fn new(
        previews: &[&Preview],
        original: [u32; 2],
        o: &Options,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let (w, h) = previews
            .first()
            .ok_or("Load at least three exposures.")?
            .mean
            .dimensions();
        if previews.len() != o.count || previews.iter().any(|v| v.mean.dimensions() != (w, h)) {
            return Err("All active analyzer exposures need matching dimensions.".into());
        }
        let calibration = std::sync::Arc::new(Calibration::new(o)?);
        let auto = if o.align {
            align::register(
                &previews.iter().map(|p| &p.mean).collect::<Vec<_>>(),
                o.rotate,
                cancel,
            )
        } else {
            vec![Pose::default(); o.count]
        };
        let mut poses = auto;
        for (t, manual) in poses.iter_mut().zip(o.manual) {
            for k in 0..2 {
                t.offset[k] =
                    t.offset[k] * original[k] as f64 / [w, h][k] as f64 + manual.offset[k];
            }
            t.angle += manual.angle;
            t.scale = manual.scale;
        }
        let mut reg = Self {
            poses,
            comparison: None,
            calibration,
            maps: Vec::new(),
            start: [0; 2],
            size: [w, h],
            original,
            working: [w, h],
            gain: vec![1.; o.count],
        };
        reg.set_grid([w, h])?;
        let images = previews
            .iter()
            .map(|f| Frame::Preview(f))
            .collect::<Vec<_>>();
        if o.calibrate && o.pair_calibration() {
            let count = (reg.size[0] * reg.size[1]) as usize;
            let rows = (0..count)
                .step_by((count / 20000).max(1))
                .map(|i| {
                    let [x, y] =
                        [i % reg.size[0] as usize, i / reg.size[0] as usize].map(|v| v as u32);
                    std::array::from_fn(|k| reg.sample(k, &images[k], x, y).value)
                })
                .collect::<Vec<_>>();
            reg.gain = align::gains(&rows).to_vec();
        }
        reg.track(&images, o, cancel)?;
        Ok(reg)
    }

    pub fn set_grid(&mut self, size: [u32; 2]) -> Result<(), String> {
        self.working = size;
        self.maps = self
            .poses
            .iter()
            .map(|p| {
                let mut pose = *p;
                for (k, v) in pose.offset.iter_mut().enumerate() {
                    *v *= size[k] as f64 / self.original[k] as f64;
                }
                pose.transform(size)
            })
            .collect();
        (self.start, self.size) = align::overlap(size, &self.maps)?;
        Ok(())
    }

    pub(super) fn sample(&self, k: usize, frame: &Frame<'_>, x: u32, y: u32) -> Reading {
        let point = self.maps[k].at((self.start[0] + x) as f64, (self.start[1] + y) as f64);
        frame.sample(point)
    }
}

/// The inspector and the tiled fitter use exactly the same interpolation,
/// sensor clipping test, gain and floating-point precision.
pub(super) struct Readings {
    pub channels: [[f64; MAX_EXPOSURES]; 3],
    pub clipped: [u16; 3],
}

impl Registration {
    pub(super) fn record(&self, images: &[Frame<'_>], x: u32, y: u32, white: f64) -> Readings {
        let mut samples = Readings {
            channels: [[0.; MAX_EXPOSURES]; 3],
            clipped: [0; 3],
        };
        for (k, frame) in images.iter().enumerate() {
            let reading = self.sample(k, frame, x, y);
            for (c, channel) in samples.channels.iter_mut().enumerate() {
                channel[k] = f64::from(reading.value[c]) * f64::from(self.gain[k]);
                if f64::from(reading.peak[c]) >= white {
                    samples.clipped[c] |= 1 << k;
                }
            }
        }
        samples
    }

    pub(super) fn estimate(
        &self,
        samples: &Readings,
        c: usize,
        o: &Options,
    ) -> Result<ChannelFit<'_>, String> {
        self.calibration.solve(
            c,
            &samples.channels[c][..o.count],
            samples.clipped[c],
            o.noise,
        )
    }
}

struct Solver<'a> {
    options: &'a Options,
    registration: &'a Registration,
}

impl Solver<'_> {
    fn pixel(&self, x: u32, y: u32, images: &[Frame<'_>]) -> Result<(Pixel, Quality), String> {
        let samples = self.registration.record(images, x, y, self.options.white);
        let mut p = Pixel {
            confidence: 1.,
            ..Default::default()
        };
        let mut quality = Quality::default();
        for c in 0..3 {
            let solution = self.registration.estimate(&samples, c, self.options)?;
            let estimate = solution.estimate;
            if samples.clipped[c] != 0 {
                quality.clipped |= 1 << c;
            }
            if solution.omitted != 0 {
                quality.recovered |= 1 << c;
            }
            if estimate.consistency.is_none() {
                quality.exact |= 1 << c;
            }
            if estimate.dark {
                quality.dark |= 1 << c;
            }
            if estimate.nonphysical {
                quality.nonphysical |= 1 << c;
            }
            let q = |v: f64| (v * 255.).round() as u8;
            quality.confidence[c] = q(estimate.confidence);
            quality.residual[c] = estimate.rms as f32;
            quality.consistency[c] = q(estimate.consistency.unwrap_or(1.));
            let values = estimate.physical(self.options.protect).map(|v| v as f32);
            if !values.iter().all(|v| v.is_finite()) {
                return Err("Calibrated samples exceed finite Stokes range.".into());
            }
            [p.i[c], p.q[c], p.u[c], p.v[c]] = values;
            p.confidence = p.confidence.min(estimate.confidence as f32);
        }
        Ok((p, quality))
    }
}

pub(super) fn solve(
    images: &[Frame<'_>],
    registration: Registration,
    o: &Options,
    cancel: &AtomicBool,
    progress: &super::super::plate::Progress,
) -> Result<Map, String> {
    if images.len() != o.count
        || o.count > MAX_EXPOSURES
        || images.iter().any(|v| v.size() != registration.working)
    {
        return Err("Use matching exposure dimensions and calibration.".into());
    }
    let nominal = registration.calibration.nominal();
    let condition = nominal.iter().map(|f| f.condition).fold(0., f64::max);
    let redundancy = nominal[0].redundancy();
    let solver = Solver {
        options: o,
        registration: &registration,
    };
    let [w, h] = registration.size;
    let count = w as usize * h as usize;
    let mut pixels = Vec::new();
    let mut quality = Vec::new();
    pixels.try_reserve_exact(count).map_err(|e| e.to_string())?;
    quality
        .try_reserve_exact(count)
        .map_err(|e| e.to_string())?;
    progress.begin(
        if registration.original == registration.working {
            "Native fit"
        } else {
            "Preview fit"
        },
        h as usize,
    );
    pixels.resize(count, Pixel::default());
    quality.resize(count, Quality::default());
    let tile = 32 * w as usize;
    let tasks = pixels
        .chunks_mut(tile)
        .zip(quality.chunks_mut(tile))
        .enumerate();
    clip_optics::try_tiles(tasks, |(i, (states, diagnostics))| {
        let rows = states
            .chunks_exact_mut(w as usize)
            .zip(diagnostics.chunks_exact_mut(w as usize));
        for (j, (row, flags)) in rows.enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err::<(), String>("Cancelled".into());
            }
            for (x, (p, q)) in row.iter_mut().zip(flags).enumerate() {
                (*p, *q) = solver.pixel(x as u32, (32 * i + j) as u32, images)?;
            }
            progress.advance();
        }
        Ok(())
    })?;
    let origin = if o.full_stokes {
        Origin::MeasuredFull
    } else {
        Origin::MeasuredLinear
    };
    Ok(Map {
        pixels,
        simulation: None,
        reference: None,
        virtual_plane: None,
        quality,
        size: [w, h],
        origin,
        condition,
        redundancy,
        pitch_mm: (o.pitch_um > 0.).then(|| {
            0.001 * o.pitch_um * registration.original[1] as f64 / registration.working[1] as f64
        }),
        registration: Some(registration),
    })
}

#[cfg(test)]
pub(super) fn reconstruct(
    images: [&Rgb32FImage; 4],
    options: Options,
    cancel: &AtomicBool,
) -> Result<Map, String> {
    let frames = images.map(|im| {
        if options.linear {
            im.clone()
        } else {
            Rgb32FImage::from_fn(im.width(), im.height(), |x, y| {
                image::Rgb(im[(x, y)].0.map(egui::ecolor::linear_from_gamma))
            })
        }
    });
    let frames = frames.map(|mean| Preview { mean, peak: None });
    let refs = frames.each_ref();
    let reg = Registration::new(
        &refs,
        [frames[0].mean.width(), frames[0].mean.height()],
        &options,
        cancel,
    )?;
    solve(
        &refs.map(Frame::Preview),
        reg,
        &options,
        cancel,
        &Default::default(),
    )
}
