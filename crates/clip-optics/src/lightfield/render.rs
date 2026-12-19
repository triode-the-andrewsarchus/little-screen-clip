use super::{
    Aperture, Focus, Projection, Radiance, Stack, Tap,
    frame::{Sum, add, check, compact},
};
use crate::{archive::Origin, sampling::bilinear};
use std::sync::atomic::AtomicBool;

impl Stack {
    /// Emitted Stokes vector into a particular fractional view. The caller
    /// maps an actual 3D ray using [super::Array::project]. Outside angular
    /// coverage the value is zero, even for a photographic negative.
    pub fn channel(&self, i: usize, c: usize, uv: [f64; 2]) -> [f32; 4] {
        let mut out = [0.; 4];
        for (view, weight) in self.array.weights(uv) {
            let state = self.frames[view].channel(i, c);
            for (s, v) in out.iter_mut().zip(state) {
                *s += weight * f64::from(v);
            }
        }
        out.map(|v| v as f32)
    }

    /// Refocus a rectangular stack with one interpolation of each input.
    /// Shift all four signed components together. Lost edge samples are
    /// black, so partially covered margins fade instead of wrapping.
    pub fn refocus(&self, focus: Focus, cancel: &AtomicBool) -> Result<Vec<Radiance>, String> {
        check(cancel)?;
        let projection = Projection::new(self.array, focus)?;
        let [w, h] = self.size().map(|n| n as usize);
        let mut image = vec![[[0.; 3]; 4]; w * h];
        let pitch = self.pitch_mm;
        crate::try_tiles(image.chunks_mut(w).enumerate(), |(y, row)| {
            check(cancel)?;
            let mut sums = vec![Sum::default(); w];
            let v = (y as f64 - (h - 1) as f64 * 0.5) * pitch;
            for &tap in &projection.taps {
                let [dx, dy] = tap.offset_mm.map(|m| m / pitch);
                for (x, sum) in sums.iter_mut().enumerate() {
                    let u = (x as f64 - (w - 1) as f64 * 0.5) * pitch;
                    let weight = projection.weight(tap, [u, v]);
                    self.integrate(sum, tap, [x as f64 + dx, y as f64 + dy], weight);
                }
            }
            for (dst, sum) in row.iter_mut().zip(sums) {
                *dst = compact(sum);
                Origin::Generated.validate(*dst)?;
            }
            Ok::<_, String>(())
        })?;
        Ok(image)
    }

    fn integrate(&self, sum: &mut Sum, tap: Tap, [x, y]: [f64; 2], weight: f64) {
        let frame = &self.frames[tap.view];
        for (k, a) in bilinear(frame.size().map(|n| n as usize), x, y) {
            add(sum, frame.at(k), weight * a);
        }
    }

    /// A horizontal or vertical epipolar slice. Its axes are position in
    /// source pixels and camera index in the chosen array row or column.
    /// The other two coordinates stay fixed. Feature slopes are parallax.
    pub fn slice(
        &self,
        vertical: bool,
        cross_pixel: usize,
        view: usize,
    ) -> Result<Vec<Radiance>, String> {
        let d = usize::from(vertical);
        let count = self.array.count;
        let size = self.size().map(|n| n as usize);
        if cross_pixel >= size[1 - d] || view >= count[1 - d] {
            return Err("Choose a pixel and a row or column within the light field.".into());
        }
        let mut result = Vec::with_capacity(size[d] * count[d]);
        let index = |x: usize, y: usize, stride: usize| {
            if vertical {
                y + x * stride
            } else {
                x + y * stride
            }
        };
        for u in 0..count[d] {
            let frame = &self.frames[index(u, view, count[0])];
            for x in 0..size[d] {
                result.push(frame.at(index(x, cross_pixel, size[0])));
            }
        }
        Ok(result)
    }

    /// Keep a single unshifted view for inspection, including its measured
    /// values. Explicit refocusing always produces simulated output.
    pub fn view(&self, index: usize, cancel: &AtomicBool) -> Result<Vec<Radiance>, String> {
        self.refocus(
            Focus {
                aperture: Aperture::View(index),
                ..Default::default()
            },
            cancel,
        )
    }
}

/// One pupil sample in the emitting plane's own coordinates. A finite
/// point may be on a tilted or displaced entrance stop.
#[derive(Clone, Copy, Debug)]
pub enum Aim {
    Point {
        offset_mm: [f64; 2],
        distance_mm: f64,
    },
    Parallel([f64; 2]),
}

impl Aim {
    pub fn slopes(self, position: [f64; 2]) -> [f64; 2] {
        match self {
            Self::Parallel(q) => q,
            Self::Point {
                offset_mm,
                distance_mm,
            } => std::array::from_fn(|k| (offset_mm[k] - position[k]) / distance_mm),
        }
    }
}

impl Stack {
    /// Evaluate the source *before* any optical elements, for a fan of
    /// rays reaching one pupil position. Both spatial axes remain on the
    /// source grid. Pupil and slope coordinates are separable here.
    pub fn illuminate(
        &self,
        aim: Aim,
        height_mm: f64,
        band: usize,
        cancel: &AtomicBool,
    ) -> Result<Vec<[f32; 4]>, String> {
        check(cancel)?;
        if band > 2 || !(height_mm > 0. && height_mm.is_finite()) {
            return Err("Check the source height and color channel.".into());
        }
        let [w, h] = self.size().map(|n| n as usize);
        let pitch = height_mm / h as f64;
        let index = |x: usize, n: usize, k: usize| {
            let s = (x as f64 - 0.5 * (n - 1) as f64) * pitch;
            self.array.project([s; 2], aim.slopes([s; 2]))[k]
        };
        let columns: Vec<_> = (0..w).map(|x| index(x, w, 0)).collect();
        let mut output = Vec::with_capacity(w * h);
        for y in 0..h {
            check(cancel)?;
            let v = index(y, h, 1);
            for &u in &columns {
                output.push(self.channel(output.len(), band, [u, v]));
            }
        }
        Ok(output)
    }
}
