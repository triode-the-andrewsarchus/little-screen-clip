use super::*;

#[test]
fn linear_gradient_follows_analytic_catenary_and_integrates_optical_distance() {
    let n = 1.5;
    let l = 31.45;
    let a = 10.;
    let delta = 0.20;
    let g = delta / a;
    for profile in [Profile::LinearY, Profile::Formula("y/10".into())] {
        let medium = Medium::new(&profile, [l * 0.5, a], n, delta, 550.).unwrap();
        let input = V::new(-l * 0.5, 0., 0.);
        let exit = medium
            .traverse(input, V::x(), 64, &mut 1000, |_| {})
            .unwrap();
        let z = g * l / n;
        let height = n / g * (z.cosh() - 1.);
        let length = n / g * z.sinh();
        let optical = n * l / 2. + n * n / (4. * g) * (2. * z).sinh();
        assert_eq!(exit.normal, V::x());
        assert!((exit.last.end.y - height).abs() < 1e-7);
        assert!((exit.direction.y / exit.direction.x - z.sinh()).abs() < 1e-8);
        assert!((exit.length_mm - length).abs() < 1e-7);
        assert!((exit.opl_mm - optical).abs() < 1e-7);
        assert!(exit.rotation_deg.abs() < 1e-12);
    }
}

#[test]
fn skew_ray_preserves_axial_momentum_and_retraces_to_the_entry() {
    let m = Medium::new(&Profile::Radial, [10., 10.], 1.65, 0.2, 560.).unwrap();
    let p = V::new(-10., 4., 2.);
    let d = V::new(1., -0.12, 0.21).normalize();
    let a = m.traverse(p, d, 128, &mut 1024, |_| {}).unwrap();
    let b = m
        .traverse(a.last.end, -a.direction, 128, &mut 1024, |_| {})
        .unwrap();
    assert!((m.at(p.x, p.y).unwrap() * d.z - a.index * a.direction.z).abs() < 1e-7);
    assert!((p - b.last.end).norm() < 1e-6 && (d + b.direction).norm() < 1e-6);
    assert!((a.opl_mm - b.opl_mm).abs() < 1e-6);
    assert!(a.rotation_deg.abs() > 0.01);
    assert!((a.rotation_deg - b.rotation_deg).abs() < 1e-5);
}

#[test]
fn side_exit_uses_the_local_gradient_and_trapped_paths_never_appear_in_air() {
    let medium = Medium::new(&Profile::ParabolicY, [90., 3.], 1.5, 0.025, 532.).unwrap();
    let d = V::new(1., -0.5, 0.).normalize();
    let p = V::new(-90., 0., 0.);
    let hit = medium.traverse(p, d, 32, &mut 5000, |_| {}).unwrap();
    assert_eq!(hit.normal, -V::y());
    assert!((hit.index - 1.475).abs() < 1e-10);
    assert!(medium.traverse(p, d, 32, &mut 3, |_| {}).is_none());
    assert!(
        Medium::new(&Profile::Formula("1/0".into()), [5., 5.], 1.5, 1., 550.)
            .unwrap()
            .at(0., 0.)
            .is_none()
    );
}

#[test]
fn refining_the_step_converges_for_an_oscillatory_index_profile() {
    let medium = Medium::new(
        &Profile::Formula("0.1*sin(2*x)*y".into()),
        [6., 6.],
        1.5,
        0.1,
        550.,
    )
    .unwrap();
    let trace = |n| {
        medium
            .traverse(V::new(-6., 1., 0.), V::x(), n, &mut 1024, |_| {})
            .unwrap()
            .last
            .end
            .y
    };
    let expected = trace(512);
    assert!((trace(64) - expected).abs() < (trace(16) - expected).abs() * 0.1);
}

#[test]
fn axial_chord_matches_the_exact_integral_of_a_radial_parabola() {
    let m = Medium::new(&Profile::Radial, [12., 5.], 1.5, 0.15, 550.).unwrap();
    let expected = 24. * (0.5 - 0.15 * (1. / 3. + 0.25));
    for estimate in m.chord(2.5, 17).unwrap() {
        assert!((estimate - expected).abs() < 1e-12);
    }
}
