use super::*;
use crate::hybrid::{Model, Ray};

const N: usize = 32;

fn pupil(center: [f64; 2], operator: impl Fn(i32, i32) -> Matrix) -> VectorPupil {
    let mut samples = vec![];
    for y in -7..=7 {
        for x in -7..=7 {
            let m = operator(x, y);
            let uv = [x, y].map(|k| f64::from(k) / 7.);
            samples.push((
                Ray {
                    pupil: uv,
                    slope: uv.map(|t| -0.07 * t),
                    path_mm: 0.,
                    point: center,
                    power: m.throughput() / 225.,
                },
                m,
            ));
        }
    }
    VectorPupil::new(N, 550., Model::Paraxial, samples).unwrap()
}

fn detector(size: [usize; 2], pitch_mm: f64) -> Detector {
    Detector {
        size,
        center_mm: [0.; 2],
        pitch_mm,
        fill: 1.,
        subsamples: 1,
    }
}

fn exposure(
    d: Detector,
    data: &[[f32; 4]],
    sample: impl Fn([f64; 2]) -> Spot,
) -> Result<Exposure<[f32; 4]>, String> {
    let span_mm = d.size.map(|n| n as f64 * d.pitch_mm);
    let source = Source {
        size: d.size,
        span_mm,
        irradiance: data,
    };
    let spots = (0..4)
        .map(|i| {
            let p = [(i % 2) as f64 - 0.5, (i / 2) as f64 - 0.5];
            Some(sample([p[0] * span_mm[0], p[1] * span_mm[1]]))
        })
        .collect();
    Atlas::new(2, spots)?.expose_stokes(source, d, &false.into())
}

#[test]
fn signed_geometric_camera_matches_jones_transfer_for_every_pixel() {
    let d = detector([33, 23], 0.1);
    let op = Matrix::between(27., -39., [C::from(0.7), C::i() * 0.43]);
    let source: Vec<_> = (0..33 * 23)
        .map(|i| {
            let v = if i % 2 == 0 { 1. } else { -1. };
            [1., v * 0.3, -v * 0.4, v * 0.82]
        })
        .collect();
    let out = exposure(d, &source, |p| {
        Spot::polarized_geometric(&pupil(p, |_, _| op), 0.)
    })
    .unwrap();
    for (a, b) in source.iter().zip(out.samples) {
        let expected = op.transfer(a.map(f64::from));
        for (actual, want) in b.into_iter().zip(expected) {
            assert!((f64::from(actual) - want).abs() < 1e-6);
        }
    }
    assert!((out.flux.landed - out.flux.transmitted).abs() < 1e-10);
    assert!(out.flux.polarization_adjustment < 1e-12);
}

fn point(size: usize, state: [f32; 4]) -> Vec<[f32; 4]> {
    let mut data = vec![[0.; 4]; size * size];
    data[size / 2 * (size + 1)] = state;
    data
}

#[test]
fn polarized_wave_energy_matches_a_retarder_through_fine_and_coarse_sensor_apertures() {
    let op = Matrix::between(49., 16., [C::from(0.43), C::new(-0.56, 0.72)]);
    let input = [1., 0.33, -0.58, -0.32];
    let expected = op.transfer(input.map(f64::from));
    let size = 79;
    let source = point(size, input);
    let native = 550e-6 / (0.01 * N as f64);
    for step in [0.5, 1., 2., 4.] {
        let d = detector([size; 2], native * step);
        let out = exposure(d, &source, |p| {
            let pupil = pupil(p, |_, _| op);
            Spot::polarized_wave(&pupil, 0.037, false, &false.into())
                .unwrap()
                .0
        })
        .unwrap();
        let mut sum = [0.; 4];
        for sample in &out.samples {
            for j in 0..4 {
                let value = f64::from(sample[j]);
                sum[j] += value;
                let ref_value = f64::from(sample[0]) * expected[j] / expected[0];
                assert!(
                    (value - ref_value).abs() < 1e-7,
                    "pitch {step}, sample {sample:?}"
                );
            }
        }
        for (a, b) in sum.into_iter().zip(expected) {
            assert!((a - b).abs() < 1e-6, "pitch {step}, {a} vs {b}");
        }
        assert!(out.flux.integration_error.abs() < out.flux.incident * 1e-7);
        assert_eq!(out.flux.truncated, 0.);
    }
}

#[test]
fn orthogonal_ramps_translate_images_with_opposite_linear_polarizations() {
    let n = 49;
    let d = detector([n; 2], 550e-6 / (0.01 * N as f64));
    let response = |p| {
        let pupil = pupil(p, |x, _| {
            let z = crate::field::phasor(f64::from(x) * 4. / N as f64);
            Matrix([z, C::default(), C::default(), z.conj()])
        });
        Spot::polarized_wave(&pupil, 0., false, &false.into())
            .unwrap()
            .0
    };
    let measure = |q| {
        exposure(d, &point(n, [1., q, 0., 0.]), response)
            .unwrap()
            .samples
    };
    let s = measure(1.);
    let p = measure(-1.);
    let mix = measure(0.);
    let peak = |v: &[[f32; 4]]| {
        v.iter()
            .enumerate()
            .max_by(|a, b| a.1[0].total_cmp(&b.1[0]))
            .unwrap()
            .0
    };
    let center = n / 2 * (n + 1);
    assert_eq!(peak(&s), center + 4);
    assert_eq!(peak(&p), center - 4);
    for ((u, v), m) in s.iter().zip(&p).zip(&mix) {
        assert!((m[0] - 0.5 * (u[0] + v[0])).abs() < 1e-7);
        assert!((m[1] - 0.5 * (u[0] - v[0])).abs() < 1e-7);
        assert!(m[1].hypot(m[2]).hypot(m[3]) <= m[0] + 1e-8);
    }
}

#[test]
fn invalid_states_cancellation_and_scalar_only_knots_do_not_return_a_stokes_image() {
    let d = detector([9, 9], 0.002);
    let scalar = |p| Spot::sampled(p, 1., vec![[0., 0., 1.]]).unwrap();
    let ok = point(9, [1., 0., 0., 0.]);
    assert!(exposure(d, &ok, scalar).err().unwrap().contains("Jones"));
    let bad = point(9, [1., -0.9, 0.7, 0.1]);
    assert!(
        exposure(d, &bad, scalar)
            .err()
            .unwrap()
            .contains("physical Stokes")
    );
    let a = Atlas::new(
        2,
        (0..4)
            .map(|i| Some(scalar([(i % 2) as f64, (i / 2) as f64])))
            .collect(),
    )
    .unwrap();
    let input = Source {
        size: d.size,
        span_mm: [0.018; 2],
        irradiance: &ok,
    };
    assert_eq!(
        a.expose_stokes(input, d, &true.into()).err().unwrap(),
        "Cancelled"
    );
    let huge = Detector {
        size: [2049, 2049],
        ..d
    };
    assert!(
        a.expose_stokes(input, huge, &false.into())
            .err()
            .unwrap()
            .contains("4 megapixels")
    );
}
