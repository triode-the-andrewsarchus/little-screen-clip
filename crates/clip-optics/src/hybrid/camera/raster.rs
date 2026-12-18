//! Conservative area resampling. Pixel edges are at integer coordinates.
//! The bilinear map of the four sides of a rectangular source cell is an
//! exact quadrilateral. Distribute the cell's energy over its intersections
//! with detector subpixels. No energy is reassigned from outside the crop.
use super::{V, check};
use std::{ops::Range, sync::atomic::AtomicBool};

type Quad = [V; 4];

pub(super) struct Patch {
    pub origin: [isize; 2],
    pub size: [usize; 2],
    pub data: Vec<f64>,
    /// Fractionally weighted source sum, including out-of-view points.
    pub total: f64,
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

impl Patch {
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
            data: vec![0.; size[0] * size[1]],
            total: 0.,
        }
    }

    pub fn deposit(
        &mut self,
        vertices: Quad,
        flux: f64,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        self.total += flux;
        if self.data.is_empty() || flux == 0. {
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
        let density = flux / area;
        let [w, _] = self.size;
        // The common axis-aligned camera is separable. This path also
        // handles both signs of magnification and wholly contained cells.
        let bounding = (hi.x - lo.x) * (hi.y - lo.y);
        if (bounding - area).abs() <= 1e-11 * area {
            for j in y {
                check(cancel)?;
                let row = density * overlap(j, lo.y, hi.y);
                for i in x.clone() {
                    self.data[j * w + i] += row * overlap(i, lo.x, hi.x);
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
        density: f64,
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
                self.data[j * self.size[0] + i] += density * area(cell.slice());
            }
        }
        Ok(())
    }
}

fn overlap(i: usize, lo: f64, hi: f64) -> f64 {
    hi.min(i as f64 + 1.) - lo.max(i as f64)
}
