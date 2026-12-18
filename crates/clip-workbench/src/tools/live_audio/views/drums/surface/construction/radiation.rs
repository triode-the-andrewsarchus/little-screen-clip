//! Coarse Rayleigh integral over the vibrating metal. These samples
//! capture cancellation and directivity, not calibrated pascals or an
//! acoustic boundary-element solution. The contact model and the renderer
//! use the identical signed surface velocities.
use super::{
    Family, Field, Pair,
    field::{RINGS, SPOKES},
    metalwork::{Sheet, unit},
};
use std::f32::consts::TAU;

const VIEWS: usize = 12;

struct Sample<'a> {
    path: [f32; VIEWS],
    weight: f32,
    shape: &'a Field,
}

fn samples<'a>(grid: &'a [Field], sheet: &Sheet) -> Vec<Sample<'a>> {
    let rays: [_; VIEWS] = std::array::from_fn(|i| {
        let z = (i as f32 + 0.5) / VIEWS as f32;
        unit(0.39 + 2.3999631 * i as f32) * (1. - z * z).sqrt()
    });
    let mut points = Vec::new();
    for (i, shape) in grid.iter().enumerate().skip(SPOKES) {
        let r = (i / SPOKES) as f32 / RINGS as f32;
        let p = unit(TAU * (i % SPOKES) as f32 / SPOKES as f32) * r;
        if !sheet.metal(p) {
            continue;
        }
        let weight = if r == 1. { 0.5 * r } else { r };
        let path = rays.map(|d| p.dot(&d));
        points.push(Sample {
            weight,
            path,
            shape,
        });
    }
    points
}

pub(super) fn project(
    grid: &[Field],
    sheet: &Sheet,
    families: &mut [Family],
    first: usize,
    stride: usize,
) {
    let points = samples(grid, sheet);
    let area = points.iter().map(|p| p.weight).sum::<f32>();
    let r = sheet.radius_mm * 0.001;
    for (k, f) in families.iter_mut().enumerate().skip(first).step_by(stride) {
        if f.hz <= 0. {
            continue;
        }
        for (lane, hz) in f.frequencies().into_iter().enumerate() {
            let ka = TAU * hz * r / super::placement::SOUND_SPEED;
            let (mut real, mut imag) = ([0.; VIEWS], [0.; VIEWS]);
            let mut power = 0.;
            for p in &points {
                let v = p.shape[k][lane];
                let q = v * p.weight;
                power += q * v;
                for i in 0..VIEWS {
                    let (s, c) = (ka * p.path[i]).sin_cos();
                    real[i] += q * c;
                    imag[i] += q * s;
                }
            }
            let sum = real
                .iter()
                .zip(imag)
                .map(|(a, b)| a * a + b * b)
                .sum::<f32>();
            if power > 1e-14 && sum > 0. {
                f.efficiency[lane] = (0.5 * ka * ka * sum / (VIEWS as f32 * area * power)).min(2.);
                // Retain sign for a fixed observer. The short, real-time
                // model projects the in-phase and quadrature components
                // to one velocity channel. Do not add independent energy.
                let rms = (sum / VIEWS as f32).sqrt();
                let directed = ((real[0] + imag[0]) / rms).clamp(-2., 2.);
                // A vanishing far-field integral cannot define a stable
                // phase. Crossfade to the signed motion near the listener,
                // never amplify a roundoff residual from a nodal pair.
                let local = grid[RINGS * SPOKES + 6][k][lane] * (area / power).sqrt();
                let mix = f.efficiency[lane] / (f.efficiency[lane] + 0.018);
                f.observer[lane] = mix * directed + (1. - mix) * local.clamp(-1.35, 1.35);
            }
        }
    }
}

pub(super) fn pressure(f: &Family) -> Pair {
    // Keep a diffuse floor for radiation outside the coarse observation
    // grid. Efficiency is a power; turn it into a pressure ratio once.
    std::array::from_fn(|i| f.observer[i] * (0.35 + 0.65 * f.efficiency[i]).sqrt())
}
