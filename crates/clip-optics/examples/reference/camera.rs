//! A tiled camera benchmark with an asymmetric object and nine distinct
//! asymmetric PSFs. Detector axes are inverted by the projection, while
//! each blur is expressed directly in detector coordinates.
use super::*;
use clip_optics::hybrid::camera::{Atlas, Detector, Source, Spot};

const SIZE: [usize; 2] = [537, 93];
const PITCH: f64 = 0.025;

fn knot(i: usize) -> Result<Option<Spot>, String> {
    let u = (i % 3) as f64 - 1.;
    let v = (i / 3) as f64 - 1.;
    let center = [
        -u * SIZE[0] as f64 * PITCH * 0.5,
        -v * SIZE[1] as f64 * PITCH * 0.5,
    ];
    let mut taps = Vec::new();
    for y in -5..=5 {
        for x in -5..=5 {
            let (x, y) = (f64::from(x), f64::from(y));
            let dx = (x + 0.3 * y - 1.1 * u) / (1.4 + 0.4 * v);
            let dy = (y + 0.7 * v) / (1.2 + 0.3 * u);
            taps.push([x * PITCH, y * PITCH, (-0.5 * (dx * dx + dy * dy)).exp()]);
        }
    }
    Spot::sampled(center, 1. - 0.2 * u * u - 0.35 * v * v, taps).map(Some)
}

pub(super) fn measure(input: &Field, cancel: &AtomicBool) -> Result<Value, String> {
    let d = Detector {
        size: SIZE,
        center_mm: [0.; 2],
        pitch_mm: PITCH,
        fill: 1.,
        subsamples: 1,
    };
    let values: Vec<_> = (0..SIZE[0] * SIZE[1])
        .map(|i| ((i * 137 + 312) % 1031) as f32 / 1031.)
        .collect();
    let source = Source {
        size: SIZE,
        span_mm: SIZE.map(|n| n as f64 * PITCH),
        irradiance: &values,
    };
    let knots = (0..9).map(knot).collect::<Result<_, _>>()?;
    let exposure = Atlas::new(3, knots)?.expose(source, d, cancel)?;
    let zoom = input.fourier_window(73, 0.437, [-2.4, 4.8], false)?;
    Ok(json!({
        "intensity":exposure.samples,
        "power":[exposure.flux.incident,exposure.flux.transmitted,exposure.flux.landed],
        "zoom":zoom.iter().map(|z|[z.re,z.im]).collect::<Vec<_>>(),
    }))
}
