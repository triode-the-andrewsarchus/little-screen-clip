//! A sampled amplitude or phase plate with a fixed physical footprint.
//! Treat a texel as a constant complex transmission over a square. Integrate
//! its overlap with the FFT sampling cell, including partially covered edges.
//! This is an amplitude projection onto the resolved grid. Destructive
//! cancellation in a cell can send power into unresolved diffraction orders.
mod bitmap;
pub use bitmap::{Bitmap, ImageMask};

use super::{AtomicBool, C, Deserialize, Grid, Ordering, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plate {
    pub center_mm: [f64; 2],
    /// The longer edge of the original rectangular image.
    pub span_mm: f64,
    pub angle_deg: f64,
    pub clear_outside: bool,
}

impl Default for Plate {
    fn default() -> Self {
        Self {
            center_mm: [0.; 2],
            span_mm: 1.,
            angle_deg: 0.,
            clear_outside: true,
        }
    }
}

impl Plate {
    /// Center one square device cell on each FFT sample. An even grid
    /// contains its negative Nyquist bin and omits its positive partner.
    pub fn aligned(g: Grid) -> Self {
        Self {
            center_mm: [-0.5 * g.pitch_mm(); 2],
            span_mm: g.span_mm(),
            clear_outside: false,
            ..Default::default()
        }
    }

    pub fn valid(self) -> bool {
        self.center_mm.iter().all(|v| v.abs() <= 1e5)
            && (1e-7..=1e4).contains(&self.span_mm)
            && self.angle_deg.abs() <= 360.
    }

    pub fn pitch_mm(self, [w, h]: [u32; 2]) -> f64 {
        self.span_mm / f64::from(w.max(h))
    }

    /// Transform to the common mask plane. A positive angle rotates
    /// clockwise as seen in the workbench, where y points down.
    pub fn corners(self, size: [u32; 2]) -> [[f64; 2]; 4] {
        let pitch = self.pitch_mm(size);
        let [a, b] = size.map(|n| f64::from(n) * pitch * 0.5);
        let center = C::new(self.center_mm[0], self.center_mm[1]);
        let rotate = C::from_polar(1., self.angle_deg.to_radians());
        [[-a, -b], [a, -b], [a, b], [-a, b]].map(|[x, y]| {
            let z = center + rotate * C::new(x, y);
            [z.re, z.im]
        })
    }

    pub fn sample(
        self,
        grid: Grid,
        size: [u32; 2],
        texel: impl Fn(u32, u32) -> C + Send + Sync,
        cancel: &AtomicBool,
    ) -> Result<Vec<C>, String> {
        if !self.valid() || size.contains(&0) {
            return Err("Invalid plate size, center or rotation.".into());
        }
        let window = Window::new(self, grid, size);
        let n = grid.side();
        let mut samples = Vec::new();
        samples
            .try_reserve_exact(grid.size())
            .map_err(|_| "Cannot allocate the image plate.")?;
        samples.resize(grid.size(), window.outside);
        crate::try_tiles(samples.chunks_mut(n * 16).enumerate(), |(strip, chunk)| {
            for (offset, row) in chunk.chunks_exact_mut(n).enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".to_owned());
                }
                let start = (strip * 16 + offset) * n;
                for (x, z) in row.iter_mut().enumerate() {
                    let [u, v] = grid.xy(start + x);
                    let center = window.position(C::new(u, v));
                    *z = window.average(center, &texel)?;
                }
            }
            Ok(())
        })?;
        Ok(samples)
    }
}

struct Window {
    center: C,
    half_size: C,
    to_pixels: C,
    cell: C,
    half_extent: f64,
    area: f64,
    size: [u32; 2],
    outside: C,
}

impl Window {
    fn new(plate: Plate, grid: Grid, size: [u32; 2]) -> Self {
        let [x, y] = plate.center_mm;
        let [w, h] = size.map(|n| 0.5 * f64::from(n));
        let to_pixels = C::from_polar(1. / plate.pitch_mm(size), -plate.angle_deg.to_radians());
        let cell = grid.pitch_mm() * to_pixels;
        Self {
            center: C::new(x, y),
            half_size: C::new(w, h),
            to_pixels,
            cell,
            half_extent: 0.5 * (cell.re.abs() + cell.im.abs()),
            area: cell.norm_sqr(),
            size,
            outside: C::from(f64::from(plate.clear_outside)),
        }
    }

    fn position(&self, point: C) -> C {
        (point - self.center) * self.to_pixels + self.half_size
    }

    fn average(&self, p: C, texel: &impl Fn(u32, u32) -> C) -> Result<C, String> {
        let h = self.half_extent;
        let range = |x: f64, n: u32| (x - h).floor() as u32..((x + h).ceil() as u32).min(n);
        let sx = range(p.re, self.size[0]);
        let sy = range(p.im, self.size[1]);
        if sx.is_empty() || sy.is_empty() {
            return Ok(self.outside);
        }
        let mut z = self.outside;
        for y in sy {
            for x in sx.clone() {
                let d = C::new(f64::from(x) - p.re, f64::from(y) - p.im);
                let a = self.coverage(d);
                if a > 0. {
                    z += (texel(x, y) - self.outside) * a;
                }
            }
        }
        if !z.re.is_finite() || !z.im.is_finite() || z.norm_sqr() > 1.000001 {
            return Err("A plate sample is non-finite or has gain.".into());
        }
        Ok(z)
    }

    fn coverage(&self, d: C) -> f64 {
        let h = self.half_extent;
        let contains = |v: f64| v <= -h && v + 1. >= h;
        if contains(d.re) && contains(d.im) {
            return 1.;
        }
        if self.cell.im == 0. {
            let overlap = |v: f64| ((v + 1.).min(h) - v.max(-h)).max(0.);
            return overlap(d.re) * overlap(d.im) / self.area;
        }
        // Traverse one CCW square around the bin in local texel units.
        let a = self.cell * C::new(0.5, 0.5);
        let b = C::new(-a.im, a.re);
        let mut polygon = Polygon::square([a, b, -a, -b]);
        for (vertical, edge) in [(false, d.re), (true, d.im)] {
            polygon = polygon.clip(vertical, edge, 1.);
            polygon = polygon.clip(vertical, edge + 1., -1.);
        }
        polygon.area() / self.area
    }
}

/// Convex square/square intersection has at most eight vertices. Clip
/// one side at a time without a heap allocation per partial texel.
#[derive(Default)]
struct Polygon {
    points: [C; 8],
    len: usize,
}

impl Polygon {
    fn square(points: [C; 4]) -> Self {
        let mut p = Self::default();
        p.points[..4].copy_from_slice(&points);
        p.len = 4;
        p
    }
    fn push(&mut self, p: C) {
        self.points[self.len] = p;
        self.len += 1;
    }
    fn clip(&self, vertical: bool, edge: f64, keep: f64) -> Self {
        let mut output = Self::default();
        if self.len < 3 {
            return output;
        }
        let side = |p: C| ((if vertical { p.im } else { p.re }) - edge) * keep;
        let mut prev = self.points[self.len - 1];
        let mut a = side(prev);
        for &p in &self.points[..self.len] {
            let b = side(p);
            if (a < 0. && b > 0.) || (b < 0. && a > 0.) {
                output.push(prev + (p - prev) * (a / (a - b)));
            }
            if b >= 0. {
                output.push(p);
            }
            prev = p;
            a = b;
        }
        output
    }
    fn area(&self) -> f64 {
        let origin = self.points[0];
        let mut twice = 0.;
        for j in 2..self.len {
            let a = self.points[j - 1] - origin;
            let b = self.points[j] - origin;
            twice += a.re * b.im - a.im * b.re;
        }
        0.5 * twice.abs()
    }
}

#[cfg(test)]
mod tests;
