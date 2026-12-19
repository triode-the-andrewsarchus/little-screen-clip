use super::*;

fn close(a: C, b: C) {
    assert!((a - b).norm() < 2e-11, "{a} vs {b}");
}

fn conserved<const N: usize>(r: &Response<N>) {
    for i in 0..2 {
        let loss = r.absorption.iter().map(|l| l[i]).sum::<f64>();
        let sum = r.ports.r[i].norm_sqr() + r.ports.t[i].norm_sqr() + r.substrate[i] + loss;
        assert!((sum - 1.).abs() < 3e-11, "sum {sum}, {r:?}");
        assert!(r.absorption.iter().all(|p| p[i] >= 0.));
    }
}

fn layer(n: f64, k: f64, thickness_nm: f64) -> Layer {
    Layer {
        index: C::new(n, k),
        thickness_nm,
    }
}

#[test]
fn a_matched_absorber_splits_interface_heat_by_beer_lambert() {
    let n = C::new(0.39, 2.42);
    for depth in [0., 0.0001, 10., 85., 5000.] {
        let r = solve(1., n, [layer(n.re, n.im, depth)], 1., 532.);
        conserved(&r);
        let attenuation = (-2. * TAU * depth * n.im / 532.).exp();
        let bare = Coefficients::conductor(n, 1.);
        assert!(r.ports.cos_t.is_none());
        for (i, reflection) in bare.into_iter().enumerate() {
            close(r.ports.r[i], reflection);
            let launched = 1. - reflection.norm_sqr();
            assert!((r.substrate[i] - launched * attenuation).abs() < 1e-12);
            assert!((r.absorption[0][i] - launched * (1. - attenuation)).abs() < 1e-12);
        }
    }
}

#[test]
fn uniform_spacer_adds_one_or_two_passes_of_phase() {
    for c in [0.2, 0.73, 0.96, 1.] {
        let bare = Coefficients::bare([1.35, 1.7], c);
        let r = solve(1.35, C::from(1.7), [layer(1.35, 0., 275.)], c, 490.);
        conserved(&r);
        let p = C::from_polar(1., TAU * 275. * 1.35 * c / 490.);
        for i in 0..2 {
            close(r.ports.r[i], bare.r[i] * p * p);
            close(r.ports.t[i], bare.t[i] * p);
        }
    }
}

#[test]
fn internally_reflected_light_can_heat_a_coating_without_a_transmitted_ray() {
    let stack = [layer(1.73, 0., 180.), layer(1.15, 0.044, 34.)];
    let r = solve(1.62, C::from(1.), stack, 0.5, 620.);
    conserved(&r);
    assert_eq!(r.ports.cos_t, None);
    assert_eq!(r.ports.t, [C::default(); 2]);
    assert!(r.absorption[1].iter().all(|a| (0.005..1.).contains(a)));
    assert_eq!(r.absorption[0], [0.; 2]);
    assert_eq!(r.substrate, [0.; 2]);
}

#[test]
fn grazing_critical_tunneling_and_thick_metal_stay_finite() {
    let gap = [layer(1., 0., 72.)];
    let critical = (1. - 1. / 1.5f64.powi(2)).sqrt();
    let at = solve(1.5, C::from(1.5), gap, critical, 530.);
    assert!(at.ports.t[0].norm_sqr() > 0.1);
    for c in [critical - 1e-12, critical, critical + 1e-12] {
        let r = solve(1.5, C::from(1.5), gap, c, 530.);
        conserved(&r);
        for i in 0..2 {
            close(at.ports.t[i], r.ports.t[i]);
        }
    }
    for c in [0., 1e-12, 0.15, 0.49, 0.5, 0.88, 1.] {
        let short = solve(1.5, C::from(1.5), gap, c, 530.);
        conserved(&short);
        let long = solve(1.5, C::from(1.5), [layer(1., 0., 5000.); 6], c, 530.);
        conserved(&long);
        if c > 0. && c < critical {
            assert!(long.ports.t[0].norm() < short.ports.t[0].norm());
        }
        let opaque = solve(1.5, C::from(1.), [layer(0.01, 20., 5000.); 6], c, 380.);
        conserved(&opaque);
        assert_eq!(opaque.ports.t, [C::default(); 2]);
        assert_eq!(opaque.absorption[1], [0.; 2]);
    }
}

#[test]
fn reversing_an_absorbing_stack_at_fixed_transverse_wavevector_is_reciprocal() {
    let stack = [
        layer(1.45, 0.03, 51.),
        layer(0.43, 3.2, 19.),
        layer(2.1, 0., 72.),
    ];
    for c in [0.17, 0.5, 0.81, 1.] {
        let forward = solve(1., C::from(1.6), stack, c, 632.8);
        let mut rev = stack;
        rev.reverse();
        let backward = solve(1.6, C::from(1.), rev, forward.ports.cos_t.unwrap(), 632.8);
        conserved(&forward);
        conserved(&backward);
        for i in 0..2 {
            close(forward.ports.t[i], backward.ports.t[i]);
            assert!((forward.ports.r[i].norm_sqr() - backward.ports.r[i].norm_sqr()).abs() > 0.001);
        }
    }
}

#[test]
fn ellipsometric_phase_is_tangential_and_absent_at_a_null() {
    let normal = Coefficients::bare([1., 1.5], 1.).ellipsometry().unwrap();
    assert!((normal.0 - 45.).abs() < 1e-12);
    assert!(normal.1.unwrap().abs() < 1e-12);
    for deg in [45.0f64, 65.] {
        let (psi, delta) = Coefficients::bare([1., 1.5], deg.to_radians().cos())
            .ellipsometry()
            .unwrap();
        assert!((0.0..45.).contains(&psi));
        assert!((delta.unwrap().abs() - if deg == 45. { 0. } else { 180. }).abs() < 1e-12);
    }
    let brewster = Coefficients::bare([1., 1.5], 1.5f64.atan().cos());
    assert_eq!(brewster.ellipsometry().unwrap().1, None);
    assert_eq!(Coefficients::bare([1., 1.], 1.).ellipsometry(), None);
}
