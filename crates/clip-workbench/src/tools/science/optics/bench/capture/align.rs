//! Registration assumes a fixed tripod with small translations. Compare local
//! contrast directions so that changing reflection intensity has less influence.
use super::solve::Color;
use nalgebra::{Matrix4, Vector4};
use std::sync::atomic::{AtomicBool, Ordering};

fn gradients(frame: &[Color], w: usize) -> Vec<[f32; 2]> {
    let lum: Vec<_> = frame.iter().map(|[r, g, b]| r + 2. * g + b).collect();
    let mut result = vec![[0.; 2]; frame.len()];
    for i in w..lum.len() - w {
        let dx = lum[i + 1] - lum[i - 1];
        let dy = lum[i + w] - lum[i - w];
        let n = (dx * dx + dy * dy + 0.0004).sqrt();
        result[i] = [dx / n, dy / n];
    }
    result
}
pub fn translations(
    frames: &[Vec<Color>; 4],
    w: u32,
    h: u32,
    cancel: &AtomicBool,
) -> [[i32; 2]; 4] {
    let r = (w.min(h) / 32).min(16) as i32;
    let mut shifts = [[0; 2]; 4];
    if r == 0 {
        return shifts;
    }
    let reference = gradients(&frames[0], w as usize);
    let stride = (w.max(h) / 80).max(1) as usize;
    let mut edges = Vec::new();
    for y in (r + 1..h as i32 - r - 1).step_by(stride) {
        for x in (r + 1..w as i32 - r - 1).step_by(stride) {
            let i = y * w as i32 + x;
            let [a, b] = reference[i as usize];
            if a * a + b * b > 0.12 {
                edges.push((i, a, b));
            }
        }
    }
    for (k, frame) in frames.iter().enumerate().skip(1) {
        let other = gradients(frame, w as usize);
        let mut best = 0.;
        for dy in -r..=r {
            if cancel.load(Ordering::Relaxed) {
                return shifts;
            }
            for dx in -r..=r {
                let delta = dy * w as i32 + dx;
                let score = edges
                    .iter()
                    .map(|&(i, a, b)| {
                        let [x, y] = other[(i + delta) as usize];
                        a * x + b * y
                    })
                    .sum::<f32>()
                    - 0.001 * edges.len() as f32 * (dx.abs() + dy.abs()) as f32;
                if score > best {
                    best = score;
                    shifts[k] = [dx, dy];
                }
            }
        }
    }
    shifts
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
