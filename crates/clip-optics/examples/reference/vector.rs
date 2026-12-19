//! A distorted exit pupil with spatially varying loss, axis and retardance.
//! Neither coordinate is constrained to land on an angular grid cell.
use super::*;
use clip_optics::{
    field::{jones::Matrix, phasor},
    hybrid::{
        Model, Ray,
        camera::{Atlas, Detector, Source, Spot},
        vector::{Focus, VectorPupil},
    },
};
use std::sync::Arc;

fn pupil(point: [f64; 2], roll: f64) -> Result<VectorPupil, String> {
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
                22. * y - 13. + roll,
                [C::from(0.91), 0.66 * phasor(retardance)],
            );
            let slope = -0.06 * x * (1. + 0.035 * (1. - x * x) * (y - 0.3));
            let ray = Ray {
                pupil: [x, y],
                slope: [slope, -0.06 * y],
                point,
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
    VectorPupil::new(64, 550., Model::Paraxial, rays)
}

fn photograph(pitch_mm: f64, cancel: &AtomicBool) -> Result<Value, String> {
    // Odd dimensions force pixel splitting at interior field boundaries.
    let size = [533, 71];
    let span_mm = size.map(|n| n as f64 * pitch_mm);
    let mut spots = Vec::new();
    for v in [-1., 0., 1.] {
        for u in [-1., 0., 1.] {
            let p = pupil(
                [-0.5 * u * span_mm[0], -0.5 * v * span_mm[1]],
                34. * u + 19. * v,
            )?;
            let (spot, _) = Spot::polarized_wave(&p, 0.037, false, cancel)?;
            spots.push(Some(spot));
        }
    }
    let data: Vec<_> = (0..size[0] * size[1])
        .map(|k| {
            let a = 0.031 * k as f64;
            let i = ((k * 71 + 139) % 617) as f64 / 617.;
            [
                i,
                0.51 * i * a.cos(),
                0.51 * i * a.sin(),
                0.73 * i * (1.4 * a).cos(),
            ]
            .map(|v| v as f32)
        })
        .collect();
    let d = Detector {
        size,
        center_mm: [0.; 2],
        pitch_mm,
        fill: 1.,
        subsamples: 1,
    };
    let s = Source {
        size,
        span_mm,
        irradiance: &data,
    };
    let out = Atlas::new(3, spots)?.expose_stokes(s, d, cancel)?;
    Ok(
        json!({"states":out.samples,"flux":[out.flux.incident,out.flux.transmitted,out.flux.landed]}),
    )
}

pub(super) fn measure(cancel: &AtomicBool) -> Result<Value, String> {
    let pupil = pupil([0.; 2], 0.)?;
    let f = Focus::new(Arc::new(pupil), 0.037, false, cancel)?;
    let analyzer = Axis {
        angle_deg: -27.,
        ellipticity_deg: 14.,
    };
    let input = [1., -0.41, 0.33, 0.58];
    let m = f.measure(input, Some(analyzer), cancel)?;
    let contrast = f.pupil.correlation(f.z_mm, input, Some(analyzer), cancel)?;
    let mut otf = Vec::new();
    for [fx, fy] in [
        [0., 0.],
        [23.271, -38.8],
        [93., 71.1],
        [-9.8, -61.5],
        [-171.79, 11.9],
    ] {
        let h = contrast
            .transfer(fx, fy, 0.004)
            .ok_or("Missing MTF sample")?;
        otf.push([fx, fy, h.re, h.im]);
    }
    Ok(json!({
        "photo":photograph(f.amplitude.grid().pitch_mm(),cancel)?,
        "states":m.states, "psf":sampled(&m.response.psf),
        "gain":m.response.gain, "peak":m.response.strehl, "otf":otf,
        "averaging_loss":f.pupil.averaging_loss(),
        "operator": f.amplitude.matrices().map(|m| m.0.map(|z| [z.re, z.im])).collect::<Vec<_>>(),
    }))
}
