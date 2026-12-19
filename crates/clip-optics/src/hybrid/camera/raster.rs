//! Conservative area resampling. Pixel edges are at integer coordinates.
//! The bilinear map of the four sides of a rectangular source cell is an
//! exact quadrilateral. Distribute the cell's energy over its intersections
//! with detector subpixels. No energy is reassigned from outside the crop.
use super::{V, check};
use std::{ops::Range, sync::atomic::AtomicBool};

type Quad = [V; 4];

pub(super) struct Plane<'a> {
    pub origin: [isize; 2],
    pub size: [usize; 2],
    pub data: &'a [f64],
}

/// Clip each projected footprint once, then apply its positive area weights
/// to all signed components. Separate planes feed the convolution tiles.
pub(super) struct Patch<const N: usize> {
    pub origin: [isize; 2],
    pub size: [usize; 2],
    data: [Vec<f64>; N],
    /// Fractionally weighted source sum, including out-of-view points.
    pub total: [f64; N],
}

pub(super) fn bounds(vertices: &[V]) -> [V; 2] {
    let mut min = V::repeat(f64::INFINITY);
    let mut max = V::repeat(f64::NEG_INFINITY);
    for v in vertices {
        min = min.inf(v);
        max = max.sup(v);
    }
    [min, max]
}

fn area(vertices: &[V]) -> f64 {
    if vertices.len() < 3 {
        return 0.;
    }
    let base = vertices[0];
    let twice: f64 = vertices[1..]
        .windows(2)
        .map(|pair| (pair[0] - base).perp(&(pair[1] - base)))
        .sum();
    twice.abs() * 0.5
}

struct Polygon {
    // Clipping a convex polygon by one half-plane adds at most one vertex.
    vertices: [V; 8],
    len: usize,
}

impl Polygon {
    fn clip(points: &[V], axis: usize, edge: f64, keep_high: bool) -> Self {
        let mut next = Self {
            vertices: [V::zeros(); 8],
            len: 0,
        };
        let Some(&last) = points.last() else {
            return next;
        };
        let mut previous = last;
        for &point in points {
            let inside = (point[axis] >= edge) == keep_high;
            if inside != ((previous[axis] >= edge) == keep_high) {
                let t = (edge - previous[axis]) / (point[axis] - previous[axis]);
                next.push(previous + (point - previous) * t);
            }
            if inside {
                next.push(point);
            }
            previous = point;
        }
        next
    }
    fn push(&mut self, v: V) {
        self.vertices[self.len] = v;
        self.len += 1;
    }
    fn slice(&self) -> &[V] {
        &self.vertices[..self.len]
    }
    fn strip(points: &[V], axis: usize, k: usize) -> Self {
        let lower = Self::clip(points, axis, k as f64, true);
        Self::clip(lower.slice(), axis, k as f64 + 1., false)
    }
}

impl<const N: usize> Patch<N> {
    pub fn plane(&self, k: usize) -> Plane<'_> {
        Plane {
            origin: self.origin,
            size: self.size,
            data: &self.data[k],
        }
    }

    fn add(&mut self, i: usize, density: [f64; N], area: f64) {
        for (dst, value) in self.data.iter_mut().zip(density) {
            dst[i] += value * area;
        }
    }

    pub fn new(extent: [V; 2], screen: [usize; 2], radius: usize) -> Self {
        let start = std::array::from_fn(|k| {
            extent[0][k]
                .floor()
                .max(-(radius as f64))
                .min((screen[k] + radius) as f64) as isize
        });
        let size = std::array::from_fn(|k| {
            let end = extent[1][k].ceil().min((screen[k] + radius) as f64) as isize;
            end.saturating_sub(start[k]).max(0) as usize
        });
        Self {
            origin: start,
            size,
            data: std::array::from_fn(|_| vec![0.; size[0] * size[1]]),
            total: [0.; N],
        }
    }

    pub fn deposit(
        &mut self,
        vertices: Quad,
        flux: [f64; N],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        for (sum, value) in self.total.iter_mut().zip(flux) {
            *sum += value;
        }
        if self.size.contains(&0) || flux == [0.; N] {
            return Ok(());
        }
        let [left, top] = self.origin;
        let q = vertices.map(|p| p - V::new(left as f64, top as f64));
        let [lo, hi] = bounds(&q);
        let [x, y]: [Range<usize>; 2] = std::array::from_fn(|k| {
            lo[k].floor() as usize..(hi[k].ceil() as usize).min(self.size[k])
        });
        if x.is_empty() || y.is_empty() {
            return Ok(());
        }
        let area = area(&q);
        if area < 1e-20 {
            return Err(
                "The image map collapses a source pixel. Refocus or increase the field grid."
                    .into(),
            );
        }
        let density = flux.map(|v| v / area);
        let [w, _] = self.size;
        // The common axis-aligned camera is separable. This path also
        // handles both signs of magnification and wholly contained cells.
        let bounding = (hi.x - lo.x) * (hi.y - lo.y);
        if (bounding - area).abs() <= 1e-11 * area {
            for j in y {
                check(cancel)?;
                let row = overlap(j, lo.y, hi.y);
                for i in x.clone() {
                    self.add(j * w + i, density, row * overlap(i, lo.x, hi.x));
                }
            }
        } else {
            self.clipped(q, density, x, y, cancel)?;
        }
        Ok(())
    }

    fn clipped(
        &mut self,
        q: Quad,
        density: [f64; N],
        x: Range<usize>,
        y: Range<usize>,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        for j in y {
            check(cancel)?;
            let row = Polygon::strip(&q, 1, j);
            if row.len < 3 {
                continue;
            }
            let [lo, hi] = bounds(row.slice());
            let a = x.start.max(lo.x.floor() as usize);
            let b = x.end.min(hi.x.ceil() as usize);
            for i in a..b {
                let cell = Polygon::strip(row.slice(), 0, i);
                self.add(j * self.size[0] + i, density, area(cell.slice()));
            }
        }
        Ok(())
    }
}

fn overlap(i: usize, lo: f64, hi: f64) -> f64 {
    hi.min(i as f64 + 1.) - lo.max(i as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_stokes_components_share_the_same_sheared_pixel_footprints() {
        let mask = [1., -0.3, 0.5, -0.1];
        let mut patch = Patch::new([V::zeros(), V::new(6., 6.)], [6, 6], 1);
        let q = [
            V::new(1., 0.25),
            V::new(4., 1.75),
            V::new(3.25, 4.),
            V::new(0.75, 3.5),
        ];
        patch.deposit(q, mask, &false.into()).unwrap();
        assert_eq!(patch.total, mask);
        for (k, weight) in mask.into_iter().enumerate() {
            let plane = patch.plane(k);
            assert!((plane.data.iter().sum::<f64>() - weight).abs() < 1e-12);
            for (&value, &i) in plane.data.iter().zip(patch.plane(0).data) {
                assert!((value - weight * i).abs() < 1e-13);
            }
        }
    }
}
