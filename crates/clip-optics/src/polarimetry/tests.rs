use super::*;
use crate::{
    C,
    field::{
        jones::{element, stokes, vector},
        phasor,
    },
};

fn sample(m: Analyzer, channel: usize, v: [C; 2]) -> f64 {
    let rotated = element(v, m.axis, [C::from(1.), phasor(m.delay[channel] / 360.)]);
    let analyzed = element(rotated, m.angle, [C::from(1.), C::from(m.leakage.sqrt())]);
    stokes(analyzed)[0] * m.exposure * m.transmission + m.black[channel]
}

#[test]
fn calibrated_rgb_analyzers_match_independent_jones_simulation() {
    let measurements = [-17., 19., 57., 110., 145., 41.].map(|angle| Analyzer {
        angle,
        axis: angle * 0.37,
        delay: if angle > 50. {
            [82., 90., 104.]
        } else {
            [0.; 3]
        },
        transmission: 0.91,
        exposure: 0.68 + angle / 400.,
        leakage: 0.02,
        black: [0.01, 0.02, 0.04],
    });
    for k in 0..3 {
        let fit = Fit::prepare(&measurements, k, true).unwrap();
        for chi in [-45., -16., 0., 13., 45.] {
            let v = vector(33., chi);
            let values = measurements.map(|m| sample(m, k, v));
            for (v, m) in values.iter().zip(measurements) {
                assert!((v - m.predict(k, stokes(vector(33., chi)))).abs() < 1e-12);
            }
            let estimate = fit.solve(&values, 2., 0.001).unwrap();
            assert!(estimate.rms < 1e-12);
            for (actual, wanted) in estimate.physical(true).into_iter().zip(stokes(v)) {
                assert!((actual - wanted).abs() < 1e-12);
            }
        }
    }
}

#[test]
fn exact_three_point_fit_has_no_independent_consistency_check() {
    let m = [0., 53., 117.].map(Analyzer::linear);
    let fit = Fit::prepare(&m, 0, false).unwrap();
    let s = [0.58, -0.04, 0.12, 0.];
    let y = m.map(|m| m.predict(0, s));
    let e = fit.solve(&y, 0.2, 0.002).unwrap();
    assert_eq!(e.consistency, None);
    assert!(e.clipped && e.confidence == 0.);
    for (actual, wanted) in e.physical(false).into_iter().zip(s) {
        assert!((actual - wanted).abs() < 1e-12);
    }
    assert_eq!(e.raw[3], 0.);
}

#[test]
fn rank_deficient_instruments_and_bad_observations_are_rejected() {
    let m = [0., 45., 90., 135.].map(Analyzer::linear);
    assert!(Fit::prepare(&m, 0, true).is_err());
    assert!(Fit::prepare(&[m[0], m[0], m[2]], 0, false).is_err());
    let fit = Fit::prepare(&m, 0, false).unwrap();
    assert!(fit.solve(&[0.5; 3], 1., 0.001).is_err());
    assert!(fit.solve(&[f64::NAN; 4], 1., 0.001).is_err());
    let dark = fit.solve(&[0.0001; 4], 1., 0.005).unwrap();
    assert_eq!(dark.consistency, Some(1.));
    assert!(dark.dark && dark.confidence < 0.01);
    let bad = fit.solve(&[0.78, 0.12, 0.54, 0.19], 1., 0.001).unwrap();
    assert_eq!(bad.consistency, Some(0.));
    let s = bad.physical(false);
    assert!(s[1].hypot(s[2]).hypot(s[3]) <= s[0] + 1e-12);
}
