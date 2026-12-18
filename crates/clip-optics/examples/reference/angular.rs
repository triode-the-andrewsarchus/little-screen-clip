//! Non-square light field with angular, spatial and spectral variation.
use clip_optics::{
    archive::Origin,
    lightfield::{Aim, Aperture, Array, Focus, Frame, Plane, Stack},
};
use serde_json::{Value, json};
use std::sync::{Arc, atomic::AtomicBool};

pub(super) fn measure(cancel: &AtomicBool) -> Result<Value, String> {
    let array = Array {
        plane: Plane::Pupil { distance_mm: 87. },
        count: [4, 3],
        center: [1.4, -0.7],
        step: [3.4, 4.2],
    };
    let sample = |index: usize| {
        let [u, v] = array.position(index);
        Frame::stokes([23, 14], Origin::Generated, None, cancel, |i| {
            let x = (i % 23) as f64;
            let y = (i / 23) as f64;
            let power =
                0.52 + 0.31 * (1.3 * x - 0.4 * y + 0.7 * u).cos() + 0.07 * (v - 0.74 * y).sin();
            let q = 0.52 * (0.73 * x + 0.2 * v).sin();
            let s = 0.62 * (0.2 * x - 0.44 * u).cos();
            let t = 0.34 * (v + y).sin();
            [1., q, s, t].map(|z| [1., 0.75, 0.4].map(|c| (c * power * z) as f32))
        })
        .map(Arc::new)
    };
    let frames = (0..array.views()).map(sample).collect::<Result<_, _>>()?;
    let field = Stack::new(array, 0.23, frames)?;
    let focus = Focus {
        z_mm: 8.3,
        aperture: Aperture::Disk {
            center: [2.1, 0.3],
            radius: 5.7,
        },
        irradiance: true,
    };
    let at = field.refocus(focus, cancel)?;
    let aim = Aim::Point {
        offset_mm: [0.6, -0.37],
        distance_mm: 41.,
    };
    let launched = field.illuminate(aim, 14. * 0.23, 1, cancel)?;
    Ok(json!({"refocus":at,"launched":launched}))
}
