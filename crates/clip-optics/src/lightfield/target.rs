//! Two additive resolution targets. The reference images extend beyond
//! the frame so changing views reveals real samples on all four sides.
use super::{Array, Frame, Plane, Stack, frame::check};
use crate::archive::Origin;
use std::sync::{Arc, atomic::AtomicBool};

const W: usize = 384;
const H: usize = 256;
const PAD: usize = 30;
const STRIDE: usize = W + 2 * PAD;
const HEIGHT: usize = H + 2 * PAD;

/// Parallel gratings, clock marks and two Siemens stars on separate
/// planes. Each has its own reveal under a linear or circular analyzer.
/// z = +10 and −10 mm yield exactly 15 and −13 pixels per camera step.
pub fn target(cancel: &AtomicBool) -> Result<Stack, String> {
    let array = Array {
        count: [5, 5],
        plane: Plane::Pupil { distance_mm: 140. },
        center: [0.; 2],
        step: [14.625; 2],
    };
    let near = plate(true, cancel)?;
    let far = plate(false, cancel)?;
    let mut frames = Vec::with_capacity(array.views());
    for view in 0..array.views() {
        let [x, y] = [view % 5, view / 5].map(|k| k as isize - 2);
        let delta = x + STRIDE as isize * y;
        let image = Frame::stokes([W as u32, H as u32], Origin::Generated, None, cancel, |k| {
            let center = (k % W + PAD) + (k / W + PAD) * STRIDE;
            let orange = near[center.wrapping_add_signed(15 * delta)];
            let sky = far[center.wrapping_add_signed(-13 * delta)];
            let a = [orange, 0.41 * orange, 0.075 * orange];
            let b = [0.07 * sky, 0.68 * sky, sky];
            let total = std::array::from_fn(|i| a[i] + b[i]);
            let difference: [f32; 3] = std::array::from_fn(|i| a[i] - b[i]);
            [
                total,
                difference.map(|s| s * 0.96),
                [0.; 3],
                difference.map(|s| s * 0.28),
            ]
        })?;
        frames.push(Arc::new(image));
    }
    Stack::new(array, 0.075, frames)
}

fn plate(near: bool, cancel: &AtomicBool) -> Result<Vec<f32>, String> {
    let mut values = vec![0.; STRIDE * HEIGHT];
    let [cx, cy] = if near { [-81., -18.] } else { [81., 18.] };
    crate::try_tiles(values.chunks_mut(STRIDE).enumerate(), |(row, line)| {
        check(cancel)?;
        let y = row as f64 - (HEIGHT - 1) as f64 / 2. - cy;
        for (x, cell) in line.iter_mut().enumerate() {
            let x = x as f64 - (STRIDE - 1) as f64 / 2. - cx;
            // Integrate the thinnest features at the center of the star.
            for i in [-1., 0., 1.] {
                for j in [-1., 0., 1.] {
                    *cell += chart(x + i / 3., y + j / 3., near) / 9.;
                }
            }
        }
        Ok::<_, String>(())
    })?;
    Ok(values)
}

fn chart(x: f64, y: f64, near: bool) -> f32 {
    let r = x.hypot(y);
    let angle = y.atan2(x);
    let n = if near { 18. } else { 30. };
    if r < 12. {
        return numeral(x, y, near);
    }
    if r < 57. {
        return if (n * angle).sin() > 0. { 0.95 } else { 0.015 };
    }
    let tick = (60. * angle).cos();
    let major = (12. * angle).cos();
    if (61.0..=70.).contains(&r) && (major > 0.99 || r > 65. && tick > 0.81) {
        return 0.93;
    }
    if (r - 60.).abs() < 0.7 || (r - 74.).abs() < 1.4 {
        return 0.75;
    }
    if r < 77. {
        return 0.026;
    }
    if (r - 85.).abs() < 0.8 && major > -0.85 {
        return 0.48;
    }
    backdrop(x, y, near)
}

fn numeral(x: f64, y: f64, one: bool) -> f32 {
    if y.abs() > 7. || x.abs() > 4.5 {
        return 0.07;
    }
    let ink = if one {
        x.abs() < 1.6 || (y < -4. && x < 0.) || y > 4.
    } else {
        y.abs() > 4.6 || y.abs() < 1.2 || x * y.signum() < -2.
    };
    if ink { 0.95 } else { 0.07 }
}

fn backdrop(x: f64, y: f64, near: bool) -> f32 {
    // A fine ruled scale follows the same depth as the adjacent target.
    let (x, y) = if near { (x, y) } else { (-x, -y) };
    if (84.0..=95.).contains(&y) && x.abs() < 65. {
        let pitch = if x < -24. {
            8.
        } else if x < 24. {
            5.
        } else {
            3.
        };
        return if x.rem_euclid(pitch) < pitch * 0.5 {
            0.86
        } else {
            0.
        };
    }
    if near {
        return 0.;
    }
    let d = |a: f64| ((a + 12.).rem_euclid(24.) - 12.).abs();
    let u = d(x);
    let v = d(y);
    if u + v < 1.9 {
        0.25
    } else if u.min(v) < 0.4 {
        0.075
    } else {
        0.018
    }
}
