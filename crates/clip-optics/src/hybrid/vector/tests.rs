use super::*;
use crate::field::jones::{stokes, vector};
use crate::field::phasor;

const SIDE: usize = 64;

fn rays(operator: impl Fn(i32, i32) -> Matrix) -> Vec<(Ray, Matrix)> {
    let m = (SIDE / 4 - 1) as i32;
    let mut samples = vec![];
    for y in -m..=m {
        for x in -m..=m {
            let uv = [x, y].map(|v| v as f64 / m as f64);
            let h = operator(x, y);
            samples.push((
                Ray {
                    pupil: uv,
                    slope: uv.map(|v| -0.05 * v),
                    point: [0.; 2],
                    path_mm: 100.,
                    power: h.throughput() / f64::from((2 * m + 1).pow(2)),
                },
                h,
            ));
        }
    }
    samples
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-11, "{a} vs {b}");
}

#[test]
fn constant_retarder_with_diattenuation_preserves_the_scalar_psf_and_all_channel_powers() {
    let m = Matrix::between(39., -28., [C::from(0.8), C::i() * 0.4]);
    let p = VectorPupil::new(SIDE, 550., Model::Paraxial, rays(|_, _| m)).unwrap();
    close(p.averaging_loss(), 0.);
    close(p.step_turns(), 0.);
    let input = vector(-18., 25.);
    let state = stokes(input);
    let target = stokes(m.apply(input));
    for z in [0., 0.04] {
        let scalar = p.geometry().response(z, false).unwrap();
        let image = p.focus(z, false, &false.into()).unwrap();
        assert_eq!(image.grid(), scalar.psf.grid());
        let mut sum = [0.; 4];
        for (j, h) in image.matrices().zip(scalar.psf.samples()) {
            let pixel = j.transfer(state);
            for c in 0..4 {
                close(pixel[c], target[c] * h.re);
                sum[c] += pixel[c];
            }
        }
        for (x, y) in sum.into_iter().zip(target) {
            close(x, y);
        }
        let r = image.response();
        close(r.gain, m.throughput());
        close(r.strehl, scalar.strehl);
        for (x, y) in r.otf.iter().zip(scalar.otf) {
            close((*x - y).norm(), 0.);
        }
    }
}

#[test]
fn opposite_phase_gradients_separate_s_and_p_by_twice_the_ramp_frequency() {
    let offset = 5;
    let samples = rays(|x, _| {
        let z = phasor(offset as f64 * x as f64 / SIDE as f64);
        Matrix([z, C::default(), C::default(), z.conj()])
    });
    let p = VectorPupil::new(SIDE, 550., Model::Paraxial, samples).unwrap();
    close(p.step_turns(), offset as f64 / SIDE as f64);
    let g = p.geometry().response(0., false).unwrap();
    let a = p.focus(0., false, &false.into()).unwrap();
    for (i, h) in a.matrices().enumerate() {
        let (row, x) = (i / SIDE * SIDE, i % SIDE);
        let s = g.psf.samples()[row + (x + SIDE - offset) % SIDE].re;
        let p = g.psf.samples()[row + (x + offset) % SIDE].re;
        let [i, q, u, v] = h.transfer([1., 0., 0., 0.]);
        close(i, 0.5 * (s + p));
        close(q, 0.5 * (s - p));
        close(u.hypot(v), 0.);
    }
}

#[test]
fn unresolved_opposite_phases_report_the_lost_flux_without_inventing_a_bright_spot() {
    let mut samples = rays(|_, _| Matrix::IDENTITY);
    let other = rays(|_, _| Matrix(Matrix::IDENTITY.0.map(|z| -z)));
    samples.extend(other);
    let p = VectorPupil::new(SIDE, 550., Model::Paraxial, samples).unwrap();
    close(p.averaging_loss(), 1.);
    close(
        p.focus(0., false, &false.into()).unwrap().response().gain,
        0.,
    );
    assert!(p.focus(0., false, &true.into()).is_err());
}

#[test]
fn crossed_and_elliptical_analyzers_follow_the_same_cached_response() {
    use crate::field::jones::Axis;
    use std::sync::Arc;
    let qwp = Matrix::between(0., 0., [C::from(1.), C::i()]);
    let p = VectorPupil::new(SIDE, 550., Model::Paraxial, rays(|_, _| qwp)).unwrap();
    let f = Focus::new(Arc::new(p), 0., false, &false.into()).unwrap();
    let input = [1., 0., 1., 0.];
    for (chi, t) in [(-45., 0.), (45., 1.), (0., 0.5)] {
        let analyzer = Some(Axis {
            angle_deg: 0.,
            ellipticity_deg: chi,
        });
        let measurement = f.measure(input, analyzer, &false.into()).unwrap();
        close(measurement.response.gain, t);
        close(measurement.states.iter().map(|v| v[3]).sum::<f64>(), 1.);
        if t > 0. {
            close(measurement.response.strehl, 1.);
            close(measurement.response.transfer(0., 0., 0.).unwrap().re, 1.);
        }
    }
    assert!(f.measure([1., 1., 1., 0.], None, &false.into()).is_err());
    assert!(f.at(true, SIDE * SIDE).is_none());
}

#[test]
fn phase_steps_remain_visible_when_each_angular_bin_contains_only_one_ray() {
    for (cycles, expected) in [(0.375, 0.375), (0.75, 0.25), (1., 0.)] {
        let samples = rays(|x, _| {
            let t = phasor(cycles * f64::from(x));
            Matrix(Matrix::IDENTITY.0.map(|v| v * t))
        });
        let p = VectorPupil::new(SIDE, 550., Model::Paraxial, samples).unwrap();
        close(p.averaging_loss(), 0.);
        close(p.step_turns(), expected);
        if cycles == 0.375 {
            assert!(p.sampling_risk(p.geometry().statistics(0.), true));
        }
    }
}

#[test]
fn sparse_complex_transfer_matches_complete_focal_images_for_arbitrary_analysis() {
    use crate::field::jones::Axis;
    use std::sync::Arc;
    let samples = rays(|x, y| {
        let x = f64::from(x);
        let y = f64::from(y);
        Matrix::between(
            x * 1.23,
            -y * 2.34,
            [0.7 * phasor(0.02 * y), 0.5 * phasor(-0.057 * x)],
        )
    });
    let p = Arc::new(VectorPupil::new(SIDE, 510., Model::Paraxial, samples).unwrap());
    let axis = Axis {
        angle_deg: -35.,
        ellipticity_deg: 13.,
    };
    let cancel = false.into();
    let states = [[1., 0., 0., 0.], [0.9, -0.5, 0.21, 0.34], [1., 0., 0., -1.]];
    for z in [0., 0.034] {
        let f = Focus::new(p.clone(), z, false, &cancel).unwrap();
        let reference = p.geometry().response(z, false).unwrap();
        let scalar = p.geometry().correlation(z, &cancel).unwrap();
        close(scalar.gain(), p.geometry().power());
        let probes = [
            [0., 0.],
            [17.21, -13.],
            [-53.8, 59.1],
            [0., -99.],
            [-180., 0.],
            [51., 74.],
            [-120., -41.],
            [220., 0.],
        ];
        for [x, y] in probes {
            let h = scalar.transfer(x, y, 0.003);
            let expected = reference.transfer(x, y, 0.003);
            assert_eq!(h.is_some(), expected.is_some());
            close(
                (h.unwrap_or_default() - expected.unwrap_or_default()).norm(),
                0.,
            );
        }
        for light in states {
            for analyzer in [None, Some(axis)] {
                let transfer = p.correlation(z, light, analyzer, &cancel).unwrap();
                let r = f.measure(light, analyzer, &cancel).unwrap().response;
                close(transfer.gain(), r.gain);
                for [x, y] in probes {
                    let h = transfer.transfer(x, y, 0.005);
                    let expected = r.transfer(x, y, 0.005);
                    assert_eq!(h.is_some(), expected.is_some());
                    close(
                        (h.unwrap_or_default() - expected.unwrap_or_default()).norm(),
                        0.,
                    );
                }
            }
        }
    }
    let c = p.correlation(0., [0.; 4], None, &cancel).unwrap();
    assert_eq!(c.transfer(0., 0., 0.), None);
    assert!(p.correlation(0., states[0], None, &true.into()).is_err());
}
