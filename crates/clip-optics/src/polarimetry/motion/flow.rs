//! A small-displacement Lucas–Kanade fit. Remove a local affine change
//! in brightness before estimating displacement. This nuisance fit helps
//! prevent exposure and offset drift from masquerading as movement.
use super::Finding;
use nalgebra::{Matrix4, Vector4};

#[derive(Default)]
struct Window {
    sum: Vector4<f64>,
    moment: Matrix4<f64>,
    count: usize,
}

impl Window {
    fn add(&mut self, [a, b]: [f32; 2], gradient: [f32; 2]) {
        let v = Vector4::new(gradient[0], gradient[1], a - b, 0.5 * (a + b));
        if v.iter().all(|x| x.is_finite()) {
            let v = v.map(f64::from);
            self.count += 1;
            self.sum += v;
            self.moment += v * v.transpose();
        }
    }

    fn fit(self, sigma: f64, scale: f64) -> Finding {
        if self.count < 40 {
            return Finding::Unknown;
        }
        let n = self.count as f64;
        let mean = self.sum / n;
        let c = self.moment / n - mean * mean.transpose();
        let floor = (sigma * 1.6).max(0.001 * mean.w.abs()).max(1e-12).powi(2);
        if mean.w <= 4. * sigma || c[(3, 3)] <= floor {
            return Finding::Unknown;
        }
        // Schur complement projects out the mean image from the two
        // gradients and the temporal difference. Constant offset has
        // already been removed when centering the covariance.
        let v = c.fixed_view::<3, 1>(0, 3);
        let s = c.fixed_view::<3, 3>(0, 0) - v * v.transpose() / c[(3, 3)];
        let g = s.fixed_view::<2, 2>(0, 0);
        let det = g.determinant();
        let trace = g.trace();
        // det / trace is a lower bound on the weaker eigenvalue.
        // One-dimensional texture cannot constrain a 2D shift.
        if trace <= 0. || det <= trace * floor.max(0.01 * trace) {
            return Finding::Unknown;
        }
        let variance = s[(2, 2)];
        if variance <= floor {
            return Finding::Quiet;
        }
        let rhs = s.fixed_view::<2, 1>(0, 2);
        let Some(inverse) = g.try_inverse() else {
            return Finding::Unknown;
        };
        let d = inverse * rhs;
        let explained = rhs.dot(&d) / variance;
        if explained < 0.65 || d.norm() > 1.75 {
            return Finding::Unresolved;
        }
        if d.norm() * scale < 0.15 {
            return Finding::Quiet;
        }
        Finding::Shift {
            pixels: [d.x, d.y].map(|v| (v * scale) as f32),
            explained: explained.clamp(0., 1.) as f32,
        }
    }
}

pub(super) struct Image {
    width: usize,
    height: usize,
    data: Vec<f32>,
}

impl Image {
    /// Box reduction propagates invalid support instead of interpolating
    /// clipped samples back into the comparison.
    fn reduced(&self) -> Self {
        let width = self.width / 2;
        let height = self.height / 2;
        let mut data = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let k = 2 * (y * self.width + x);
                let j = k + self.width;
                data.push(
                    0.25 * (self.data[k] + self.data[k + 1] + self.data[j] + self.data[j + 1]),
                );
            }
        }
        Self {
            width,
            height,
            data,
        }
    }

    pub fn pyramid(
        [width, height]: [usize; 2],
        sample: impl Fn(u32, u32) -> f32 + Sync,
        cancel: &super::AtomicBool,
    ) -> Result<Vec<Self>, String> {
        let mut data = vec![0.; width * height];
        crate::try_tiles(data.chunks_mut(width).enumerate(), |(y, row)| {
            super::cancelled(cancel)?;
            for (x, v) in row.iter_mut().enumerate() {
                *v = sample(x as u32, y as u32);
            }
            Ok::<_, String>(())
        })?;
        let mut levels = vec![Self {
            width,
            height,
            data,
        }];
        while let Some(last) = levels.last() {
            if levels.len() >= 3 || last.width.min(last.height) < 24 {
                break;
            }
            super::cancelled(cancel)?;
            levels.push(last.reduced());
        }
        Ok(levels)
    }
}

fn window(a: &Image, b: &Image, x: usize, y: usize) -> Window {
    let mut patch = Window::default();
    let w = a.width;
    let difference =
        |k: usize, j: usize| 0.25 * ((a.data[k] - a.data[j]) + (b.data[k] - b.data[j]));
    for v in y.saturating_sub(5).max(1)..(y + 6).min(a.height - 1) {
        for u in x.saturating_sub(5).max(1)..(x + 6).min(w - 1) {
            let i = v * w + u;
            patch.add(
                [a.data[i], b.data[i]],
                [difference(i + 1, i - 1), difference(i + w, i - w)],
            );
        }
    }
    patch
}

pub(super) fn estimate(a: &[Image], b: &[Image], sigma: f64, [x, y]: [usize; 2]) -> Finding {
    let mut result = Finding::Unknown;
    for (i, (left, right)) in a.iter().zip(b).enumerate() {
        let scale = (1 << i) as f64;
        let value = window(left, right, x >> i, y >> i).fit(sigma / scale, scale);
        if matches!(value, Finding::Shift { .. }) {
            return value;
        }
        if value.rank() > result.rank() {
            result = value;
        }
        // Wider windows are a fallback for underconstrained or large
        // displacements. Do not paint motion from a distant object onto
        // a well-constrained quiet patch at the finest available level.
        if value == Finding::Quiet {
            break;
        }
    }
    result
}
