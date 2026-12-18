//! A distorted exit pupil with spatially varying loss, axis and retardance.
//! Neither coordinate is constrained to land on an angular grid cell.
use super::*;
use clip_optics::{
    field::{jones::Matrix, phasor},
    hybrid::{
        Model, Ray,
        vector::{Focus, VectorPupil},
    },
};
use std::sync::Arc;

pub(super) fn measure(cancel: &AtomicBool) -> Result<Value, String> {
    let mut rays = vec![];
    for y in -15..=15 {
        for x in -15..=15 {
            if x * x + y * y > 225 {
                continue;
            }
            let [x, y] = [x, y].map(|v| f64::from(v) / 15.);
            let retardance = 0.24 * (x - 0.2) * (y + 0.7);
            let op = Matrix::between(
                37. * x,
                22. * y - 13.,
                [C::from(0.91), 0.66 * phasor(retardance)],
            );
            let slope = -0.06 * x * (1. + 0.035 * (1. - x * x) * (y - 0.3));
            let ray = Ray {
                pupil: [x, y],
                slope: [slope, -0.06 * y],
                point: [0.; 2],
                path_mm: 550e-6 * (0.22 * (x * x + y * y) + 0.07 * x * x * y),
                power: (0.8 + 0.2 * x) * op.throughput(),
            };
            rays.push((ray, op));
        }
    }
    let count = rays.len() as f64;
    for (ray, _) in &mut rays {
        ray.power /= count;
    }
    let pupil = VectorPupil::new(64, 550., Model::Paraxial, rays)?;
    let f = Focus::new(Arc::new(pupil), 0.037, false, cancel)?;
    let analyzer = Axis {
        angle_deg: -27.,
        ellipticity_deg: 14.,
    };
    let m = f.measure([1., -0.41, 0.33, 0.58], Some(analyzer), cancel)?;
    Ok(json!({
        "states":m.states, "psf":sampled(&m.response.psf),
        "gain":m.response.gain, "peak":m.response.strehl,
        "averaging_loss":f.pupil.averaging_loss(),
        "operator": f.amplitude.matrices().map(|m| m.0.map(|z| [z.re, z.im])).collect::<Vec<_>>(),
    }))
}
