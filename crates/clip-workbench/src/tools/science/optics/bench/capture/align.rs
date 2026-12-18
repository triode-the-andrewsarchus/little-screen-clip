//! Registration maps reference pixel centers to each exposure. Estimate a
//! coarse translation on normalized gradients, then refine the similarity
//! transform at progressively smaller steps on a bounded set of edges.
use super::solve::Color;
use image::Rgb32FImage;
use nalgebra::{Matrix4, Vector4};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub offset: [f64; 2],
    pub angle: f64,
    pub scale: f64,
}
impl Default for Pose {
    fn default() -> Self {
        Self {
            offset: [0.; 2],
            angle: 0.,
            scale: 1.,
        }
    }
}

/// Affine map in pixel center coordinates. Rotation is about the image center.
#[derive(Clone, Copy, Debug)]
pub struct Transform {
    origin: [f64; 2],
    a: f64,
    b: f64,
}
impl Pose {
    pub fn transform(self, [w, h]: [u32; 2]) -> Transform {
        let [dx, dy] = self.offset;
        let (y, x) = self.angle.to_radians().sin_cos();
        let (a, b) = (x * self.scale, y * self.scale);
        let [cx, cy] = [w, h].map(|v| 0.5 * (v - 1) as f64);
        Transform {
            origin: [cx * (1. - a) + cy * b + dx, cy * (1. - a) - cx * b + dy],
            a,
            b,
        }
    }
}
impl Transform {
    pub fn at(self, x: f64, y: f64) -> [f64; 2] {
        [
            self.origin[0] + self.a * x - self.b * y,
            self.origin[1] + self.b * x + self.a * y,
        ]
    }
}

fn gradients(frame: &Rgb32FImage) -> Vec<[f32; 2]> {
    let mut result = vec![[0.; 2]; frame.len() / 3];
    let w = frame.width() as usize;
    let lum = frame
        .pixels()
        .map(|v| v[0] + 2. * v[1] + v[2])
        .collect::<Vec<_>>();
    for row in 1..frame.height().saturating_sub(1) as usize {
        for x in 1..w.saturating_sub(1) {
            let i = row * w + x;
            let dx = lum[i + 1] - lum[i - 1];
            let dy = lum[i + w] - lum[i - w];
            let n = (dx * dx + dy * dy + 0.0004).sqrt();
            result[i] = [dx / n, dy / n];
        }
    }
    result
}

struct Edge {
    x: i32,
    y: i32,
    vector: [f32; 2],
}

struct Matcher<'a> {
    samples: &'a [Edge],
    target: &'a [[f32; 2]],
    size: [u32; 2],
}

impl Matcher<'_> {
    fn coarse(&self, r: i32, cancel: &AtomicBool) -> Pose {
        let mut best = 0.;
        let mut pose = Pose::default();
        let w = self.size[0] as i32;
        for dy in -r..=r {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            for dx in -r..=r {
                let score = self
                    .samples
                    .iter()
                    .map(|e| {
                        let [a, b] = e.vector;
                        let [x, y] = self.target[((e.y + dy) * w + e.x + dx) as usize];
                        a * x + b * y
                    })
                    .sum::<f32>()
                    - 0.001 * self.samples.len() as f32 * (dx.abs() + dy.abs()) as f32;
                if score > best {
                    best = score;
                    pose.offset = [dx as f64, dy as f64];
                }
            }
        }
        pose
    }

    fn cost(&self, pose: Pose) -> f64 {
        let [w, h] = self.size.map(|v| v as usize);
        let t = pose.transform(self.size);
        let (sin, cos) = pose.angle.to_radians().sin_cos();
        let mut error = 0.;
        for e in self.samples {
            let [x, y] = t.at(e.x as f64, e.y as f64);
            if x < 0. || y < 0. || x >= (w - 1) as f64 || y >= (h - 1) as f64 {
                error += 1.;
                continue;
            }
            let i = x as usize + y as usize * w;
            let (u, v) = (x.fract() as f32, y.fract() as f32);
            let grad = |k: usize| {
                let a = self.target[i][k] * (1. - u) + self.target[i + 1][k] * u;
                let b = self.target[i + w][k] * (1. - u) + self.target[i + w + 1][k] * u;
                f64::from(a * (1. - v) + b * v)
            };
            let [a, b] = e.vector.map(f64::from);
            let dx = a * cos - b * sin - grad(0);
            let dy = a * sin + b * cos - grad(1);
            error += (dx * dx + dy * dy).min(1.);
        }
        error / self.samples.len().max(1) as f64
    }

    fn refine(&self, mut pose: Pose, rotate: bool, cancel: &AtomicBool) -> Pose {
        let mut best = self.cost(pose);
        if self.samples.len() < 8 || best < 1e-9 {
            return pose;
        }
        let angular = (120. / self.size[0].max(self.size[1]) as f64).min(1.);
        for step in [1., 0.5, 0.25, 0.125, 0.0625, 0.03125] {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            for _ in 0..3 {
                let start = pose;
                for k in 0..if rotate { 3 } else { 2 } {
                    for sign in [-1., 1.] {
                        let mut trial = pose;
                        if k == 2 {
                            trial.angle = (trial.angle + step * sign * angular).clamp(-3., 3.);
                        } else {
                            trial.offset[k] += step * sign;
                        }
                        let cost = self.cost(trial);
                        if cost + 1e-6 < best {
                            best = cost;
                            pose = trial;
                        }
                    }
                }
                if start == pose {
                    break;
                }
            }
        }
        pose
    }
}

pub fn register(frames: &[&Rgb32FImage], rotate: bool, cancel: &AtomicBool) -> Vec<Pose> {
    let mut poses = vec![Pose::default(); frames.len()];
    let (w, h) = frames[0].dimensions();
    let r = (w.min(h) / 32).min(16) as i32;
    if r == 0 {
        return poses;
    }
    let reference = gradients(frames[0]);
    let stride = (w.max(h) / 80).max(1) as usize;
    let mut samples = Vec::new();
    for y in (r + 1..h as i32 - r - 1).step_by(stride) {
        for x in (r + 1..w as i32 - r - 1).step_by(stride) {
            let vector = reference[(y * w as i32 + x) as usize];
            if vector[0] * vector[0] + vector[1] * vector[1] > 0.12 {
                samples.push(Edge { x, y, vector });
            }
        }
    }
    if samples.is_empty() {
        return poses;
    }
    for (i, frame) in frames.iter().enumerate().skip(1) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let target = gradients(frame);
        let m = Matcher {
            samples: &samples,
            target: &target,
            size: [w, h],
        };
        poses[i] = m.refine(m.coarse(r, cancel), rotate, cancel);
    }
    poses
}

/// Crop a common rectangle whose corners remain inside every transformed
/// frame. Affine maps preserve convexity, so the interior is valid too.
pub fn overlap(size: [u32; 2], maps: &[Transform]) -> Result<([u32; 2], [u32; 2]), String> {
    let last = size.map(|n| (n - 1) as f64);
    let mut low = [0f64; 2];
    let mut high = last;
    for m in maps {
        let point = m.at(0.5 * last[0], 0.5 * last[1]);
        for k in 0..2 {
            let d = point[k] - 0.5 * last[k];
            low[k] = low[k].max(-d);
            high[k] = high[k].min(last[k] - d);
        }
    }
    let center = [(low[0] + high[0]) * 0.5, (low[1] + high[1]) * 0.5];
    let radius = [(high[0] - low[0]) * 0.5, (high[1] - low[1]) * 0.5];
    let mut factor = 1f64;
    for m in maps {
        let mid = m.at(center[0], center[1]);
        for k in 0..2 {
            let extent = m.a.abs() * radius[k] + m.b.abs() * radius[1 - k];
            let limit = mid[k].min(last[k] - mid[k]);
            factor = factor.min(limit / extent.max(1e-10));
        }
    }
    if factor <= 0. || radius.iter().any(|v| *v <= 0.) {
        return Err("The registered exposures have no common area.".into());
    }
    let start =
        std::array::from_fn(|i| (center[i] - factor * radius[i] - 1e-7).ceil().max(0.) as u32);
    let extent: [u32; 2] = std::array::from_fn(|i| {
        let end = (center[i] + factor * radius[i] + 1e-7).floor() as u32;
        (end + 1).saturating_sub(start[i])
    });
    if extent.contains(&0) {
        return Err("No pixel centers remain after alignment.".into());
    }
    Ok((start, extent))
}

// Solve g0 A + g90 C = g45 B + g135 D at many pixels with mean gain 1.
// A weak prior toward equal exposures regularizes nearly uniform scenes.
pub fn gains(rows: &[[Color; 4]]) -> [f32; 4] {
    let mut matrix = Matrix4::<f64>::zeros();
    for row in rows.iter().step_by((rows.len() / 20000).max(1)) {
        let v = row.map(|[r, g, b]| f64::from(0.2126 * r + 0.7152 * g + 0.0722 * b));
        let scale = v.iter().sum::<f64>();
        if scale < 0.08 || v.iter().any(|&x| x > 0.96) {
            continue;
        }
        let a = Vector4::new(v[0], -v[1], v[2], -v[3]) / scale;
        matrix += a * a.transpose();
    }
    let reg = matrix.trace() * 0.0002 + 1e-6;
    let Some(g) = (matrix + Matrix4::identity() * reg)
        .lu()
        .solve(&Vector4::repeat(1.))
    else {
        return [1.; 4];
    };
    let gain = g * (4. / g.sum());
    if gain.iter().any(|v| !(0.5..=2.).contains(v)) {
        return [1.; 4];
    }
    std::array::from_fn(|i| gain[i] as f32)
}
