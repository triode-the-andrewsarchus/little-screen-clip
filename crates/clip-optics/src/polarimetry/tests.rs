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
        noise_scale: [1.; 3],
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

#[test]
fn four_linear_analyzers_give_the_analytic_covariance_at_every_angle() {
    let instrument = [0., 45., 90., 135.].map(Analyzer::linear);
    let fit = Fit::prepare(&instrument, 0, false).unwrap();
    let sigma = 0.005;
    let cov = fit.covariance(sigma).unwrap();
    let [Some(i), Some(q), Some(u), None] = cov.components() else {
        panic!("V is unmeasured")
    };
    for (measured, expected) in [(i, sigma), (q, 2f64.sqrt() * sigma), (u, q)] {
        assert!((measured - expected).abs() < 1e-14);
    }
    for angle in -180..=180 {
        let noise = cov.analyzer(angle as f64).unwrap();
        assert!((noise - 0.75f64.sqrt() * sigma).abs() < 1e-14);
    }
    let state = [1., 0.3, -0.4, 0.];
    let derived = cov.precision(state);
    assert!((derived.linear.unwrap() - 1.5 * sigma).abs() < 1e-14);
    assert!((derived.azimuth_deg.unwrap() - q.to_degrees()).abs() < 1e-12);
    assert_eq!(derived.ellipticity_deg, None);
    assert_eq!(derived.circular, None);
    assert_eq!(cov.precision([0.01, 0.001, 0., 0.]), Precision::default());
    assert!(fit.covariance(0.).is_none());
    assert!(fit.covariance(f64::NAN).is_none());
    assert!(cov.deviation([1.; 4]).is_none());
    let weights = [0.2126, 0.7152, 0.0722];
    let mono = Covariance::combine_rgb([cov; 3], weights);
    let factor = weights.into_iter().map(|x| x * x).sum::<f64>().sqrt();
    assert!((mono.components()[0].unwrap() - sigma * factor).abs() < 1e-14);
}

#[test]
fn repeated_reading_with_triple_noise_has_one_ninth_the_weight() {
    let mut a = [0., 45., 90., 0.].map(Analyzer::linear);
    a[3].noise_scale[0] = 3.;
    let values = [0.6, 0.5, 0.4, 0.9];
    let red = Fit::prepare(&a, 0, false).unwrap();
    let fit = red.solve(&values, 1., 0.01).unwrap();
    for (value, expected) in fit.raw.into_iter().zip([1.03, 0.23, -0.03, 0.]) {
        assert!((value - expected).abs() < 1e-13);
    }
    assert!((fit.rms - ((0.03f64.powi(2) + 0.27f64.powi(2)) / 4.).sqrt()).abs() < 1e-13);
    assert!((fit.reduced_chi2.unwrap() - 90.).abs() < 1e-10);
    let green = Fit::prepare(&a, 1, false)
        .unwrap()
        .solve(&values, 1., 0.)
        .unwrap();
    assert!((green.raw[0] - 1.15).abs() < 1e-13);
    assert!(green.reduced_chi2.is_none());
    let cov = red.covariance(1.).unwrap();
    assert!((cov.matrix()[0][1] + 0.1).abs() < 1e-12);
    assert!((cov.analyzer(0.).unwrap().powi(2) - 0.9).abs() < 1e-12);
    a[0].noise_scale[0] = 0.;
    assert!(Fit::prepare(&a, 0, false).is_err());
    let old: Analyzer = serde_json::from_str(r#"{"angle":23.0,"exposure":1.0}"#).unwrap();
    assert_eq!(old, Analyzer::linear(23.));
}

#[test]
fn circular_poles_keep_signed_v_precision_but_have_no_preferred_linear_axis() {
    let mut instrument = [0., 45., 90., 135., 0., 90.].map(Analyzer::linear);
    for m in &mut instrument[4..] {
        m.axis = 45.;
        m.delay = [90.; 3];
    }
    let cov = Fit::prepare(&instrument, 0, true)
        .unwrap()
        .covariance(0.01)
        .unwrap();
    for sign in [-1., 1.] {
        let precision = cov.precision([1., 0., 0., sign]);
        assert_eq!(precision.azimuth_deg, None);
        assert_eq!(precision.ellipticity_deg, None);
        assert_eq!(precision.linear, None);
        let sigma = 0.01 * (2. + 2. / 3f64).sqrt();
        assert!((precision.circular.unwrap() - sigma).abs() < 1e-14);
        assert!((precision.degree.unwrap() - sigma).abs() < 1e-14);
    }
}
