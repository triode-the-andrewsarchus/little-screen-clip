use super::MAX_BYTES;
use crate::{
    archive::{Header, Origin, Samples, Simulation},
    sampling::footprint,
};
use std::sync::atomic::{AtomicBool, Ordering};

/// Four RGB triplets in I,Q,U,V order. All four are signed linear values
/// except I, which is nonnegative. They are never display encoded.
pub type Radiance = [[f32; 3]; 4];

enum Data {
    Rgb(Vec<[f32; 3]>),
    Polarized(Vec<Radiance>),
}

/// One registered angular view. Ordinary photographs keep only linear RGB.
pub struct Frame {
    size: [u32; 2],
    data: Data,
    origin: Origin,
    simulation: Option<Simulation>,
}

pub(super) fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled light-field calculation.".into());
    }
    Ok(())
}

fn pixels([w, h]: [u32; 2], samples: Samples) -> Result<usize, String> {
    let n = u64::from(w) * u64::from(h);
    if w.max(h) > 16384
        || w.min(h) < 2
        || n > 48_000_000
        || n > (MAX_BYTES / samples.stride()) as u64
    {
        return Err("Check view size. A view must fit the light-field budget and be 2 to 16,384 pixels on each side.".into());
    }
    Ok(n as usize)
}

impl Frame {
    pub fn rgb(
        size: [u32; 2],
        cancel: &AtomicBool,
        mut sample: impl FnMut(usize) -> [f32; 3],
    ) -> Result<Self, String> {
        let mut data = Vec::with_capacity(pixels(size, Samples::RadianceRgb32)?);
        for k in 0..size[1] {
            check(cancel)?;
            for j in 0..size[0] {
                let rgb = sample((k * size[0] + j) as usize);
                if !rgb.iter().all(|x| x.is_finite() && *x >= 0.) {
                    return Err("A radiance channel is negative or non-finite.".into());
                }
                data.push(rgb);
            }
        }
        Ok(Self {
            size,
            data: Data::Rgb(data),
            origin: Origin::Generated,
            simulation: None,
        })
    }

    pub fn stokes(
        size: [u32; 2],
        origin: Origin,
        simulation: Option<Simulation>,
        cancel: &AtomicBool,
        mut sample: impl FnMut(usize) -> Radiance,
    ) -> Result<Self, String> {
        let mut data = Vec::with_capacity(pixels(size, Samples::StokesRgb32)?);
        for k in 0..size[1] {
            check(cancel)?;
            for j in 0..size[0] {
                let ray = sample((k * size[0] + j) as usize);
                origin.validate(ray)?;
                data.push(ray);
            }
        }
        Ok(Self {
            size,
            data: Data::Polarized(data),
            origin,
            simulation,
        })
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    pub fn samples(&self) -> Samples {
        match self.data {
            Data::Rgb(_) => Samples::RadianceRgb32,
            Data::Polarized(_) => Samples::StokesRgb32,
        }
    }

    pub fn origin(&self) -> Origin {
        self.origin
    }
    pub fn simulation(&self) -> Option<Simulation> {
        self.simulation
    }

    pub fn compatible(&self, other: &Self) -> bool {
        self.size == other.size
            && self.samples() == other.samples()
            && self.origin == other.origin
            && self.simulation == other.simulation
    }

    pub fn at(&self, k: usize) -> Radiance {
        match &self.data {
            Data::Rgb(rgb) => [rgb[k], [0.; 3], [0.; 3], [0.; 3]],
            Data::Polarized(p) => p[k],
        }
    }

    pub(super) fn channel(&self, k: usize, c: usize) -> [f32; 4] {
        match &self.data {
            Data::Rgb(rgb) => [rgb[k][c], 0., 0., 0.],
            Data::Polarized(p) => p[k].map(|v| v[c]),
        }
    }

    /// Box integration of each signed component. Negative Q,U,V survive.
    pub(super) fn resized(&self, size: [u32; 2], cancel: &AtomicBool) -> Result<Self, String> {
        let at = |i: usize| {
            let xy = [i as u32 % size[0], i as u32 / size[0]];
            let mut sum = [[0.; 3]; 4];
            footprint(xy, self.size, size, |x, y, w| {
                add(&mut sum, self.at((y * self.size[0] + x) as usize), w);
            });
            compact(sum)
        };
        match self.data {
            Data::Rgb(_) => Self::rgb(size, cancel, |i| at(i)[0]),
            Data::Polarized(_) => Self::stokes(size, self.origin, self.simulation, cancel, at),
        }
    }

    pub(super) fn write(&self, bytes: &mut Vec<u8>) {
        let samples: &[[f32; 3]] = match &self.data {
            Data::Rgb(rgb) => rgb,
            Data::Polarized(p) => p.as_flattened(),
        };
        for &rgb in samples {
            bytes.extend_from_slice(rgb.map(f32::to_le_bytes).as_flattened());
        }
    }

    pub(super) fn read(h: &Header, raw: &[u8], cancel: &AtomicBool) -> Result<Self, String> {
        let size = [h.width, h.height];
        let count = pixels(size, h.samples)?;
        let mut data = match h.samples {
            Samples::RadianceRgb32 => Data::Rgb(Vec::with_capacity(count)),
            Samples::StokesRgb32 => Data::Polarized(Vec::with_capacity(count)),
            _ => return Err("Choose a light-field file.".into()),
        };
        let stride = h.samples.stride();
        for row in raw.chunks_exact(h.width as usize * stride) {
            check(cancel)?;
            for sample in row.chunks_exact(stride) {
                let p = h.stokes_at(sample)?;
                match &mut data {
                    Data::Rgb(rgb) => rgb.push(p[0]),
                    Data::Polarized(rays) => rays.push(p),
                }
            }
        }
        Ok(Self {
            size,
            data,
            origin: h.origin,
            simulation: h.simulation,
        })
    }
}

pub(super) type Sum = [[f64; 3]; 4];

pub(super) fn add(sum: &mut Sum, v: Radiance, w: f64) {
    for (d, s) in sum.iter_mut().flatten().zip(v.into_iter().flatten()) {
        *d += w * f64::from(s);
    }
}
pub(super) fn compact(sum: Sum) -> Radiance {
    sum.map(|row| row.map(|v| v as f32))
}
