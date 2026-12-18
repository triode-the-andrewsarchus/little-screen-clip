//! Full-size photographic relays. A single padded FFT spans the photograph.
//! Only the local pixel operations may be tiled. Splitting the FFT at tile
//! boundaries would change the spatial frequencies passed by a physical mask.
use super::{C, Field, Model, Region, Relay, polarized::integrate_impulse};
use crate::{
    field::Grid,
    illumination::Source,
    mask::{Mask, Preset},
};
use std::sync::atomic::{AtomicBool, Ordering};

pub const MAX_SIDE: usize = 8192;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Layout {
    size: [usize; 2],
    side: usize,
}

fn efficient(mut n: usize) -> bool {
    if !n.is_multiple_of(2) {
        return false;
    }
    for radix in [2, 3, 5] {
        while n.is_multiple_of(radix) {
            n /= radix;
        }
    }
    n == 1
}

impl Layout {
    /// Keeps the original sample pitch and rounds the padded window up
    /// to an even 5-smooth side, without stretching the shorter edge.
    pub fn new(size: [u32; 2], padding: f64) -> Result<Self, String> {
        if size.contains(&0) || !(1.0..=4.).contains(&padding) {
            return Err("Choose a nonempty image and 1× to 4× native padding.".into());
        }
        let need = (f64::from(size[0].max(size[1])) * padding).ceil() as usize;
        let side = (need.max(8)..=MAX_SIDE).find(|&n| efficient(n))
            .ok_or_else(|| format!("A {need}-pixel window exceeds the {MAX_SIDE}-sample limit. Reduce padding or crop the source."))?;
        Ok(Self {
            size: size.map(|v| v as usize),
            side,
        })
    }

    pub fn side(self) -> usize {
        self.side
    }

    pub fn pixels(self) -> usize {
        self.size[0] * self.size[1]
    }

    /// Physical length is measured along the long side of the unpadded image.
    pub fn grid(self, long_mm: f64, nm: f64) -> Result<Grid, String> {
        Grid::sampled(
            self.side,
            long_mm / self.size[0].max(self.size[1]) as f64,
            nm,
        )
    }

    pub fn corner(self) -> [usize; 2] {
        self.size.map(|w| self.side / 2 - w / 2)
    }

    /// Maps a sample in the square object window to the rectangular photo.
    /// Outside the source support, the field must be zero even for phase slides.
    pub fn source(self, i: usize) -> Option<usize> {
        let [left, top] = self.corner();
        let x = (i % self.side).checked_sub(left)?;
        let y = (i / self.side).checked_sub(top)?;
        let [w, h] = self.size;
        (x < w && y < h).then_some(y * w + x)
    }

    fn coordinates(self, pixel: usize) -> [usize; 2] {
        let [left, top] = self.corner();
        [left + pixel % self.size[0], top + pixel / self.size[0]]
    }

    /// Index in the padded object plane for a pixel of the original photo.
    pub fn object_index(self, pixel: usize) -> usize {
        let [x, y] = self.coordinates(pixel);
        y * self.side + x
    }

    /// Index in the detector FFT array for a pixel in the output crop.
    /// Two forward transforms send j to −j modulo N. With an even original
    /// width this crop starts one pixel past the input's left edge.
    pub fn detector(self, pixel: usize, upright: bool) -> usize {
        let i = if upright {
            pixel
        } else {
            self.pixels() - 1 - pixel
        };
        let [x, y] = self.coordinates(i);
        ((self.side - y) % self.side) * self.side + (self.side - x) % self.side
    }

    /// Fill only the illuminated rectangle, directly from a linear sample
    /// reader. Allocation is fallible before the first write to the window.
    pub fn object(
        self,
        grid: Grid,
        cancel: &AtomicBool,
        sample: impl Fn(usize) -> C + Send + Sync,
    ) -> Result<Field, String> {
        if grid.side() != self.side {
            return Err("The photo and field have different FFT windows.".into());
        }
        let mut data = Vec::new();
        data.try_reserve_exact(grid.size())
            .map_err(|_| "Cannot allocate the native optical field.")?;
        data.resize(grid.size(), C::default());
        let [w, h] = self.size;
        let [left, top] = self.corner();
        let start = top * self.side;
        let image = &mut data[start..start + h * self.side];
        crate::try_tiles(
            image.chunks_mut(16 * self.side).enumerate(),
            |(k, lines)| {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".to_owned());
                }
                for (row, line) in lines.chunks_exact_mut(self.side).enumerate() {
                    let j = (k * 16 + row) * w;
                    for (col, z) in line[left..left + w].iter_mut().enumerate() {
                        *z = sample(j + col);
                    }
                }
                Ok(())
            },
        )?;
        Field::from_samples(grid, data)
    }
}

/// One spectral band at the original photographic sample spacing. Only
/// the physical detector crop is retained between wavelength evaluations.
/// The detector coordinates use the pitch at `reference_nm`.
pub struct Exposure<'a> {
    pub layout: Layout,
    pub grid: Grid,
    pub relay: &'a Relay,
    pub mask: &'a Mask,
    pub image_mask: Option<&'a [C]>,
    pub cancel: &'a AtomicBool,
    pub reference_nm: f64,
    pub upright: bool,
}

pub struct Signal {
    pub values: Vec<f32>,
    pub warnings: Vec<String>,
}

impl Exposure<'_> {
    pub fn pupil(&self) -> Result<Grid, String> {
        let nm = self.grid.nm();
        if self.layout.side() != self.grid.side() || !(1.0..=1e7).contains(&self.reference_nm) {
            return Err("Invalid photo sampling or reference wavelength.".into());
        }
        if self
            .relay
            .lenses
            .iter()
            .any(|l| !l.valid() || l.focal(nm) <= 0. || l.focal(self.reference_nm) <= 0.)
        {
            return Err("Invalid relay focal length or spacing.".into());
        }
        if self.cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        if self.relay.model == Model::Ideal {
            self.grid.focal(self.relay.lenses[0].focal(nm))
        } else {
            Ok(self.grid)
        }
    }

    pub(super) fn fixed(&self) -> Result<(Field, Grid), String> {
        if self.relay.model != Model::Ideal {
            return Err("Independent emitters require an ideal shift-invariant 4f relay.".into());
        }
        let g = self.pupil()?;
        let output = g.focal(self.relay.lenses[1].focal(g.nm()))?;
        let mask = self.mask.fixed(g, self.image_mask, self.cancel)?;
        Ok((mask, output))
    }

    pub(super) fn ratio(&self) -> f64 {
        if self.relay.model == Model::Ideal {
            self.relay.magnification(self.reference_nm) / self.relay.magnification(self.grid.nm())
        } else {
            1.
        }
    }

    pub(super) fn extent_mm(&self) -> f64 {
        let [w, h] = self.layout.size;
        w.max(h) as f64 * self.grid.pitch_mm()
    }

    // Integrate in f64 even when an individual mode falls below the
    // precision of the exported detector. Avoid a second crop per mode.
    fn accumulate(
        &self,
        pixels: &mut [f64],
        field: Field,
        coherent: bool,
        weight: f64,
    ) -> Result<(), String> {
        let ratio = self.ratio();
        crate::try_tiles(pixels.chunks_mut(16384).enumerate(), |(chunk, line)| {
            if self.cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".to_owned());
            }
            for (j, p) in line.iter_mut().enumerate() {
                let i = self.layout.detector(chunk * 16384 + j, self.upright);
                let value = field.grid.interpolate(i, ratio, |k| {
                    let z = field.data[k];
                    if coherent { z.norm_sqr() } else { z.re.max(0.) }
                });
                *p += weight * value;
                if !(*p as f32).is_finite() {
                    return Err("Invalid detector intensity.".to_owned());
                }
            }
            Ok(())
        })
    }

    pub(super) fn propagate_object(
        &self,
        object: &mut Field,
        patch: Option<Region>,
        warnings: &mut Vec<String>,
    ) -> Result<Option<Field>, String> {
        let mut reference = patch
            .filter(|_| self.mask.preset == Preset::Matched)
            .map(|r| r.window(object, false));
        if let Some(f) = &mut reference {
            self.relay.illuminate(f, self.cancel, warnings)?;
        }
        self.relay.illuminate(object, self.cancel, warnings)?;
        Ok(reference)
    }

    fn coherent(
        &self,
        mut object: Field,
        patch: Option<Region>,
        warnings: &mut Vec<String>,
    ) -> Result<Field, String> {
        let reference = self.propagate_object(&mut object, patch, warnings)?;
        self.mask.modulate(
            &mut object,
            reference.as_ref(),
            self.image_mask,
            self.cancel,
        )?;
        drop(reference);
        self.relay.project(&mut object, self.cancel, warnings)?;
        Ok(object)
    }

    fn independent(&self, sample: impl Fn(usize) -> C + Send + Sync) -> Result<Field, String> {
        let (mut kernel, output) = self.fixed()?;
        kernel.fft(false);
        for v in kernel.samples_mut() {
            *v = C::from(v.norm_sqr());
        }
        let image = self
            .layout
            .object(self.grid, self.cancel, |i| C::from(sample(i).norm_sqr()))?;
        integrate_impulse(kernel, image, output, self.cancel)
    }

    /// Mix the image of one mutually coherent field with that of independent
    /// emitters. The latter contribute their irradiances only, even if the
    /// source reader specified phase. No PSF or intermediate image is retained.
    pub fn scalar(
        &self,
        coherent: f64,
        patch: Option<Region>,
        sample: impl Fn(usize) -> C + Send + Sync,
    ) -> Result<Signal, String> {
        self.illuminated(Source::default(), coherent, patch, sample, || {})
    }

    pub(super) fn check_source(
        &self,
        source: Source,
        share: f64,
        patch: Option<Region>,
    ) -> Result<(), String> {
        self.pupil()?;
        if patch.is_some_and(|p| !p.valid()) {
            return Err("Invalid template region.".into());
        }
        if (share < 1. || source.extended()) && self.mask.preset.adaptive() {
            return Err("An ensemble of sources needs a fixed pupil mask.".into());
        }
        if share < 1. && self.relay.model != Model::Ideal {
            return Err("Independent light needs an ideal relay.".into());
        }
        Ok(())
    }

    /// Stream the direction integral, retaining just one propagation and
    /// the cropped f64 intensity sum. A fraction 1 − share of the light can
    /// come from independent pixels when the relay is shift invariant.
    /// Notify the caller after each completed direction and independent image.
    pub fn illuminated(
        &self,
        source: Source,
        share: f64,
        patch: Option<Region>,
        sample: impl Fn(usize) -> C + Send + Sync,
        mut advance: impl FnMut(),
    ) -> Result<Signal, String> {
        self.check_source(source, share, patch)?;
        let plan = source.mixture(share)?;
        let mut warnings = source.warnings(self.grid, self.extent_mm(), &plan.directions);
        let mut integrated = vec![0.; self.layout.pixels()];
        for mode in plan.directions {
            let mut field = self.layout.object(self.grid, self.cancel, &sample)?;
            mode.illuminate(&mut field);
            let image = self.coherent(field, patch, &mut warnings)?;
            self.accumulate(&mut integrated, image, true, mode.weight)?;
            advance();
        }
        if plan.independent > 0. {
            self.accumulate(
                &mut integrated,
                self.independent(sample)?,
                false,
                plan.independent,
            )?;
            advance();
        }
        warnings.sort();
        warnings.dedup();
        let values = integrated.into_iter().map(|v| v as f32).collect();
        Ok(Signal { values, warnings })
    }
}

#[cfg(test)]
mod tests;
