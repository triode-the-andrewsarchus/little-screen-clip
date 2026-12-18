//! Piecewise bilinear distortion measured at the field knots. Interpolate
//! positions independently of throughput. Otherwise an obscured pupil would
//! spuriously pull the image toward the origin.
use super::{
    Detector, Source, Spot, V, check,
    raster::{Patch, bounds},
};
use nalgebra::{Matrix2x3, Matrix3, Vector3};
use std::sync::atomic::AtomicBool;

pub(super) struct Mesh {
    intervals: usize,
    cells: Vec<Cell>,
}

#[derive(Clone, Copy)]
struct Cell {
    x: usize,
    y: usize,
    origin: V,
    dx: V,
    dy: V,
    twist: V,
}

impl Cell {
    fn point(self, u: f64, v: f64) -> V {
        self.origin + self.dx * u + self.dy * v + self.twist * (u * v)
    }
    fn corners(self, [u, s]: [f64; 2], [v, t]: [f64; 2]) -> [V; 4] {
        [
            self.point(u, v),
            self.point(s, v),
            self.point(s, t),
            self.point(u, t),
        ]
    }
    fn invert(self, target: V) -> Option<[f64; 2]> {
        let [lo, hi] = bounds(&self.corners([0., 1.], [0., 1.]));
        let scale = (hi - lo).norm().max(1e-9);
        if (target - hi).max() > 1e-10 * scale || (lo - target).max() > 1e-10 * scale {
            return None;
        }
        let (mut u, mut v) = (0.5, 0.5);
        for _ in 0..20 {
            let err = target - self.point(u, v);
            if err.norm() <= scale * 1e-11 {
                let clamped = [u, v].map(|k| k.clamp(0., 1.));
                return ((u - clamped[0]).abs().max((v - clamped[1]).abs()) < 1e-8)
                    .then_some(clamped);
            }
            let du = self.dx + self.twist * v;
            let dv = self.dy + self.twist * u;
            let det = du.perp(&dv);
            if det == 0. {
                break;
            }
            u += err.perp(&dv) / det;
            v += du.perp(&err) / det;
        }
        None
    }

    fn handedness(self) -> Result<bool, String> {
        let det = self.dx.perp(&self.dy);
        let a = self.dx.perp(&self.twist);
        let b = self.twist.perp(&self.dy);
        if [det, det + a, det + b, det + a + b]
            .iter()
            .any(|v| v.abs() < 1e-20 || v.signum() != det.signum())
        {
            return Err("The projected field folds or collapses. Increase field sampling or refocus the camera.".into());
        }
        Ok(det > 0.)
    }
    fn rasterize<const N: usize>(
        self,
        patch: &mut Patch<N>,
        source: Source<'_, [f32; N]>,
        n: usize,
        corner: [usize; 2],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let xs = spans(self.x, source.size[0], n, corner[0]);
        for y in spans(self.y, source.size[1], n, corner[1]) {
            check(cancel)?;
            let start = y.pixel * source.size[0];
            for x in &xs {
                let flux =
                    source.irradiance[start + x.pixel].map(|v| f64::from(v) * x.weight * y.weight);
                let q = self.corners(x.range, y.range);
                patch.deposit(q, flux, cancel)?;
            }
        }
        Ok(())
    }
}

/// Approximate only the unobserved displacement at dark field points.
/// No response is imputed there. Rank loss means there is no unique map.
fn continuation(side: usize, spots: &[Option<Spot>]) -> Result<Vec<V>, String> {
    let coord = |i: usize| Vector3::new((i % side) as f64, (i / side) as f64, 1.);
    let mut gram = Matrix3::zeros();
    let mut rhs = Matrix2x3::zeros();
    for (i, spot) in spots.iter().enumerate() {
        if let Some(spot) = spot {
            let p = coord(i);
            gram += p * p.transpose();
            rhs += V::from(spot.center_mm) * p.transpose();
        }
    }
    let inv=gram.try_inverse().ok_or("Too few visible field points for a 2D image. Open the stop, reduce the source size or increase the field grid.")?;
    let fit = rhs * inv;
    Ok(spots
        .iter()
        .enumerate()
        .map(|(i, s)| {
            s.as_ref()
                .map_or_else(|| fit * coord(i), |p| V::from(p.center_mm))
        })
        .collect())
}

impl Mesh {
    pub fn new(side: usize, spots: &[Option<Spot>]) -> Result<Self, String> {
        let q = continuation(side, spots)?;
        let n = side - 1;
        let mut cells = Vec::with_capacity(n * n);
        let mut sign = None;
        for y in 0..n {
            for x in 0..n {
                let i = y * side + x;
                let origin = q[i];
                let dx = q[i + 1] - origin;
                let dy = q[i + side] - origin;
                let twist = q[i + side + 1] - origin - dx - dy;
                let cell = Cell {
                    x,
                    y,
                    origin,
                    dx,
                    dy,
                    twist,
                };
                let direction = cell.handedness()?;
                if sign.is_some_and(|s| s != direction) {
                    return Err("Two neighboring fields project with opposite orientation. A single image sheet is required.".into());
                }
                sign = Some(direction);
                cells.push(cell);
            }
        }
        Ok(Self {
            intervals: n,
            cells,
        })
    }
    pub fn position(&self, uv: [f64; 2]) -> Option<[f64; 2]> {
        if !uv.iter().all(|f| (0.0..=1.).contains(f)) {
            return None;
        }
        let n = self.intervals;
        let [u, v] = uv.map(|a| a * n as f64);
        let [x, y] = [u, v].map(|a| (a as usize).min(n - 1));
        Some(
            self.cells[y * n + x]
                .point(u - x as f64, v - y as f64)
                .into(),
        )
    }
    pub fn object_at(&self, position: [f64; 2]) -> Option<[f64; 2]> {
        self.cells.iter().find_map(|&c| {
            let [u, v] = c.invert(position.into())?;
            let n = self.intervals as f64;
            Some([(c.x as f64 + u) / n, (c.y as f64 + v) / n])
        })
    }
    pub fn on_sensor(&self, d: Detector, size: [usize; 2]) -> Self {
        let pitch = d.subpitch_mm();
        let center = V::from(d.center_mm);
        let offset = V::from(size.map(|w| w as f64 * 0.5));
        let cells = self
            .cells
            .iter()
            .map(|&c| Cell {
                origin: (c.origin - center) / pitch + offset,
                dx: c.dx / pitch,
                dy: c.dy / pitch,
                twist: c.twist / pitch,
                ..c
            })
            .collect();
        Self {
            intervals: self.intervals,
            cells,
        }
    }

    /// A field node sees parts of up to four adjacent cells. Accumulate
    /// only their bounding rectangle and the necessary sensor guard band.
    pub fn project<const N: usize>(
        &self,
        i: usize,
        source: Source<'_, [f32; N]>,
        screen: [usize; 2],
        radius: usize,
        cancel: &AtomicBool,
    ) -> Result<Patch<N>, String> {
        let n = self.intervals;
        let (x, y) = (i % (n + 1), i / (n + 1));
        let mut vertices = Vec::with_capacity(16);
        let mut neighbors = Vec::with_capacity(4);
        for v in y.saturating_sub(1)..=y.min(n - 1) {
            for u in x.saturating_sub(1)..=x.min(n - 1) {
                let c = self.cells[v * n + u];
                vertices.extend(c.corners([0., 1.], [0., 1.]));
                neighbors.push((c, [x - u, y - v]));
            }
        }
        let mut patch = Patch::new(bounds(&vertices), screen, radius);
        for (cell, corner) in neighbors {
            cell.rasterize(&mut patch, source, n, corner, cancel)?;
        }
        Ok(patch)
    }
}

struct Span {
    pixel: usize,
    range: [f64; 2],
    weight: f64,
}

/// Split source pixels at field cell boundaries. Integrate the triangular
/// basis exactly over each part. For very coarse input, refine further so
/// distortion and changing weights remain visible inside a source pixel.
fn spans(cell: usize, pixels: usize, n: usize, corner: usize) -> Vec<Span> {
    let a = cell * pixels / n;
    let b = ((cell + 1) * pixels).div_ceil(n);
    let scale = n as f64 / pixels as f64;
    let point = |k: usize| (k as f64 * scale - cell as f64).clamp(0., 1.);
    let mut result = Vec::with_capacity(b - a);
    for pixel in a..b {
        let (lo, hi) = (point(pixel), point(pixel + 1));
        let parts = ((hi - lo) * 16. - 1e-10).ceil().max(1.) as usize;
        let step = (hi - lo) / parts as f64;
        for j in 0..parts {
            let start = lo + j as f64 * step;
            let mid = start + step * 0.5;
            let basis = if corner == 1 { mid } else { 1. - mid };
            result.push(Span {
                pixel,
                range: [start, start + step],
                weight: basis * step / scale,
            });
        }
    }
    result
}
