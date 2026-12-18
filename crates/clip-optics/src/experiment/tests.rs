use super::*;
use std::f64::consts::PI;
fn grid() -> Grid {
    Grid::new(128, 0.01, 500.).unwrap()
}
fn run(e: &Experiment, g: Grid) -> Observation {
    e.run(&e.illumination(g, g.span_mm()), &false.into())
        .unwrap()
}
fn power(a: &Observation, ix: usize) -> f64 {
    jones::stokes(a.detector.samples().nth(ix).unwrap())[0]
}
fn center(a: &Observation) -> f64 {
    let g = a.detector.grid();
    let k = g.size() / 2 + g.side() / 2;
    a.ensemble.as_ref().map_or_else(|| power(a, k), |s| s[k][0])
}

#[test]
fn every_preset_produces_finite_fields_and_a_real_signal() {
    for (kind, _) in Kind::ALL {
        let e = Experiment::preset(kind);
        let g = Grid::new(128, 0.02, 550.).unwrap();
        let a = run(&e, g);
        assert!(a.detector.power() > 0., "{kind:?}");
        assert!(a.intermediate.power().is_finite());
        assert!(a.stokes().iter().all(|v| v.iter().all(|x| x.is_finite())));
        assert!(e.run(&e.illumination(g, 2.), &true.into()).is_err());
    }
}

#[test]
fn diffraction_agrees_with_sinc_zeros_and_young_fringe_spacing() {
    let g = grid();
    let mut s = Experiment {
        slit_mm: 0.16,
        period_mm: 0.32,
        radius_mm: 0.4,
        ..Experiment::preset(Kind::Slit)
    };
    let c = g.size() / 2 + g.side() / 2;
    let first = run(&s, g);
    let pixel = first.detector.grid().pitch_mm();
    let zero = g.wavelength_mm() * s.distance_mm / s.slit_mm;
    assert!((zero / pixel - 8.).abs() < 1e-12);
    assert!(power(&first, c + 8) < 1e-20 * center(&first));
    let expected = (2. / PI).powi(2);
    assert!((power(&first, c + 4) / center(&first) - expected).abs() < 0.004);
    s.kind = Kind::Young;
    let double = run(&s, g);
    let period = g.wavelength_mm() * s.distance_mm / s.period_mm;
    assert!((period / pixel - 4.).abs() < 1e-12);
    assert!(power(&double, c + 2) < 1e-20 * center(&double));
    assert!((power(&double, c + 4) / center(&double) - expected).abs() < 0.004);
}

#[test]
fn mich_and_mach_ports_conserve_power_and_count_mirror_displacement() {
    for (kind, travel) in [(Kind::Michelson, 0.125), (Kind::MachZehnder, 0.25)] {
        let mut s = Experiment {
            tilt_mrad: 0.,
            ..Experiment::preset(kind)
        };
        assert!(center(&run(&s, grid())) < 1e-22);
        s.delay_um = travel;
        assert!((center(&run(&s, grid())) - 1.).abs() < 1e-13);
        s.reflectivity = 0.34;
        s.tilt_mrad = 2.5;
        s.arm_deg = 37.;
        let a = run(&s, grid());
        s.bright_port = true;
        let b = run(&s, grid());
        for (a, b) in a.stokes().iter().zip(b.stokes()) {
            assert!((a[0] + b[0] - 1.).abs() < 1e-12);
        }
    }
}

#[test]
fn analytic_visibility_includes_polarization_projection_and_temporal_coherence() {
    let g = grid();
    let mut s = Experiment {
        tilt_mrad: 0.,
        arm_deg: 60.,
        overlap: 0.7,
        coherence_um: 1.,
        ..Experiment::preset(Kind::MachZehnder)
    };
    for delay in [0., 0.25, 0.5, 1., 5.] {
        s.delay_um = delay;
        let want = 0.5 * (1. - 0.35 * (-0.5 * delay * delay).exp() * (4. * PI * delay).cos());
        assert!((center(&run(&s, g)) - want).abs() < 1e-12);
    }
    let mut p = Experiment {
        tilt_mrad: 0.,
        ..Experiment::preset(Kind::Polarization)
    };
    assert!((center(&run(&p, g)) - 0.5).abs() < 1e-12);
    p.analyzer = Some(45.);
    assert!((center(&run(&p, g)) - 0.5).abs() < 1e-12);
    p.delay_um = 0.25;
    assert!(center(&run(&p, g)) < 1e-20);
}

#[test]
fn tilted_interferometer_fringe_period_is_lambda_over_direction_cosine_difference() {
    let g = grid();
    let s = Experiment {
        tilt_mrad: 1000. * (g.wavelength_mm() / (16. * g.pitch_mm())).asin(),
        ..Experiment::preset(Kind::MachZehnder)
    };
    let a = run(&s, g);
    let c = g.size() / 2 + g.side() / 2;
    for j in 0..32 {
        let want = 0.5 * (1. - (2. * PI * j as f64 / 16.).cos());
        assert!((power(&a, c + j) - want).abs() < 1e-13);
    }
}

#[test]
fn etalon_resonance_and_newton_dark_center_follow_round_trip_phase() {
    let g = grid();
    let mut e = Experiment {
        tilt_mrad: 0.,
        delay_um: 10.,
        reflectivity: 0.8,
        ..Experiment::preset(Kind::Etalon)
    };
    assert!((center(&run(&e, g)) - 1.).abs() < 1e-12);
    e.delay_um += 0.125;
    assert!((center(&run(&e, g)) - (0.2_f64 / 1.8).powi(2)).abs() < 1e-12);
    let mut rings = Experiment::preset(Kind::Rings);
    assert!(center(&run(&rings, g)) < 1e-19);
    rings.delay_um = 0.125;
    assert!((center(&run(&rings, g)) - 1.).abs() < 1e-12);
}

#[test]
fn stress_plate_is_unitary_and_crossed_analyzers_reveal_isochromatics() {
    let g = grid();
    let mut s = Experiment {
        radius_mm: 0.5,
        retardance_nm: 1000.,
        ..Experiment::preset(Kind::Stress)
    };
    let a = run(&s, g);
    let c = g.size() / 2 + g.side() / 2;
    assert!(center(&a) < 1e-23);
    let expected = (PI * 2. * 0.08 / 0.25).sin().powi(2);
    assert!((power(&a, c + 20 * g.side() + 20) - expected).abs() < 1e-12);
    s.analyzer = None;
    let b = run(&s, g);
    assert!((power(&b, c + 20 * g.side() + 20) - 1.).abs() < 1e-12);
}
