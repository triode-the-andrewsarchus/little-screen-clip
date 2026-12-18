use super::*;
use crate::field::jones::Jones;
use std::f64::consts::{FRAC_1_SQRT_2, TAU};

#[test]
fn a_half_wave_q_plate_flips_helicity_and_winds_phase_by_twice_q() {
    let g = Grid::new(16, 0.02, 532.).unwrap();
    let mask = Field::generate(g, |_, _| C::from(1.));
    for order in [-3, -2, -1, 1, 2, 3] {
        let plate = PolarMask {
            axis: Axis {
                angle_deg: 23.,
                ellipticity_deg: 0.,
            },
            pattern: Pattern {
                order,
                orientation: Orientation::Azimuth,
                ..Default::default()
            },
            delay_nm: g.nm() * 0.5,
            ..Default::default()
        };
        for sign in [-1., 1.] {
            let mut wave = Jones::polarized(mask.clone(), 0., 45. * sign);
            plate.filter(&mut wave, &mask, &false.into()).unwrap();
            for (i, beam) in wave.samples().enumerate() {
                let [x, y] = g.xy(i);
                if x == 0. && y == 0. {
                    assert!(stokes(beam)[0] < 1e-28);
                    continue;
                }
                let phi = (-y).atan2(x);
                let a = C::from_polar(
                    FRAC_1_SQRT_2,
                    sign * (order as f64 * phi + 46f64.to_radians()),
                );
                assert!((beam[0] - a).norm() < 1e-12);
                assert!((beam[1] + sign * C::i() * a).norm() < 1e-12);
                near(stokes(beam), [1., 0., 0., -sign]);
            }
        }
    }
}

#[test]
fn a_geometric_phase_grating_sends_opposite_circular_states_to_opposite_orders() {
    let g = Grid::new(32, 0.01, 550.).unwrap();
    let fg = g.focal(100.).unwrap();
    let mask = Field::generate(fg, |_, _| C::from(1.));
    let plate = PolarMask {
        pattern: Pattern {
            orientation: Orientation::Grating,
            period_mm: fg.span_mm() / 3.,
            ..Default::default()
        },
        delay_nm: 275.,
        ..Default::default()
    };
    let center = g.size() / 2 + g.side() / 2;
    let relay = Relay::default();
    for sign in [-1., 0., 1.] {
        let mut source = vec![[0.; 4]; g.size()];
        source[center] = [1., 0., 0., sign];
        let obs = relay
            .image(
                &Emitter::new(g, source).unwrap(),
                &mask,
                plate,
                &false.into(),
            )
            .unwrap();
        let a = 0.5 * (1. + sign);
        let b = 0.5 * (1. - sign);
        near(obs.detector[center + 3], [a, 0., 0., -a]);
        near(obs.detector[center - 3], [b, 0., 0., b]);
        assert!((obs.detector.iter().map(|s| s[0]).sum::<f64>() - 1.).abs() < 1e-11);
        assert!((obs.response.gain - 1.).abs() < 1e-12);
        for i in [center - 3, center + 3] {
            assert!((obs.response.psf.samples()[i].re - 0.5).abs() < 1e-12);
        }
    }
}

// Independent direct sum for a half-wave plate with a drawn axis angle
// ψ/2. Two forward transforms contribute the sum of the object and
// detector indices in the exponent, and one amplitude Jacobian.
fn direct(mask: &Field, point: usize, at: usize, [s, p]: [C; 2]) -> Stokes {
    let mut sum = [C::default(); 2];
    let n = mask.grid().side();
    let offset = |i: usize| (i % n) as f64 - n as f64 * 0.5;
    for (i, z) in mask.samples().iter().enumerate() {
        let cycles = -(offset(i) * (offset(point) + offset(at))
            + offset(i / n) * (offset(point / n) + offset(at / n)))
            / n as f64;
        let e = C::from_polar(1., TAU * cycles) / (n * n) as f64 / 0.75;
        // |z| times a HWP at half arg(z).
        sum[0] += e * (z.re * s + z.im * p);
        sum[1] += e * (z.im * s - z.re * p);
    }
    stokes(sum)
}

#[test]
fn drawn_axes_obey_the_full_mueller_convolution_and_inverted_scale() {
    let g = Grid::new(8, 0.016, 590.).unwrap();
    let mut relay = Relay::default();
    relay.lenses[1].focal_mm = 75.;
    let pupil = Field::generate(g.focal(100.).unwrap(), |x, y| {
        C::from_polar(
            (-(x * x + y * y) * 0.5).exp(),
            3.1 * x - 2.7 * y + 0.3 * x * y,
        )
    });
    let mask = PolarMask {
        pattern: Pattern {
            orientation: Orientation::Drawing,
            ..Default::default()
        },
        delay_nm: 295.,
        ..Default::default()
    };
    let mut source = vec![[0.; 4]; g.size()];
    let mut reference = source.clone();
    for (point, axis) in [
        (11, vector(11., -35.)),
        (47, vector(38., 7.)),
        (47, vector(-52., -7.)),
        (51, vector(-9., 13.)),
    ] {
        for (a, b) in source[point].iter_mut().zip(stokes(axis)) {
            *a += b;
        }
        for (at, dst) in reference.iter_mut().enumerate() {
            for (a, b) in dst.iter_mut().zip(direct(&pupil, point, at, axis)) {
                *a += b;
            }
        }
    }
    let emitter = Emitter::new(g, source).unwrap();
    let image = relay.image(&emitter, &pupil, mask, &false.into()).unwrap();
    for (&actual, expected) in image.detector.iter().zip(reference) {
        near(actual, expected);
    }
    let a = image.masked.iter().sum::<f64>() * pupil.grid().pitch_mm().powi(2);
    let b = image.detector.iter().map(|v| v[0]).sum::<f64>()
        * image.response.psf.grid().pitch_mm().powi(2);
    assert!((a - b).abs() < 1e-13);
}
