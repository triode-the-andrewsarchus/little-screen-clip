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

#[test]
fn gaussian_etalon_agrees_with_round_trip_correlations_up_to_high_finesse() {
    // Independent sum with a normalized tail ≤ R^(n+1). Do not use the
    // production kernel or its quadrature to evaluate the reference.
    let mut e = Experiment::preset(Kind::Etalon);
    for r in [0.08_f64, 0.72, 0.98, 0.9999] {
        e.reflectivity = r;
        let n = (1e-13_f64.ln() / r.ln()).ceil() as usize;
        for (detuning, sigma) in [
            (0., 1e-7),
            (0.00003, 0.0001),
            (0.007, 0.02),
            (0.13, 0.27),
            (0.07, 1.8),
            (0.42, 11.),
        ] {
            let opd = (20. + detuning) * 0.0005;
            e.coherence_um = 1000. * opd / sigma;
            let phase = 2. * PI * (opd / 0.0005 - 20.);
            let mut reference = 1.;
            let mut amplitude = 1.;
            for k in 1..=n {
                amplitude *= r;
                let t = k as f64 * sigma;
                if t > 9. {
                    break;
                }
                reference += 2. * amplitude * (-0.5 * t * t).exp() * (phase * k as f64).cos();
            }
            reference *= (1. - r) / (1. + r);
            let actual = e.etalon_transmission(opd, 500.);
            assert!(
                (actual - reference).abs() < 2e-10,
                "{r} {sigma} {detuning}: {actual} vs {reference}"
            );
        }
    }
}

#[test]
fn wedge_ports_conserve_each_stokes_component_and_recover_incoherent_limit() {
    let g = Grid::new(32, 0.01, 500.).unwrap();
    let mut e = Experiment {
        axis_deg: 21.,
        ellipticity_deg: -16.,
        reflectivity: 0.8,
        analyzer: Some(15.),
        ..Experiment::preset(Kind::Etalon)
    };
    let mut input = e.illumination(g, g.span_mm());
    input.analyzer(15., 0.);
    let incident = jones::stokes(input.samples().next().unwrap());
    for (angle, overlap, length) in [
        (0., 1., 0.),
        (90., 0.4, 90.),
        (37., 0.85, 52.),
        (-90., 0., 0.),
        (20., 1., 0.05),
    ] {
        e.angle_deg = angle;
        e.overlap = overlap;
        e.coherence_um = length;
        e.bright_port = false;
        let t = run(&e, g);
        assert_eq!(t.ensemble.is_some(), overlap < 1. || length > 0.);
        e.bright_port = true;
        let r = run(&e, g);
        let ts = t.stokes();
        for (i, (a, b)) in ts.iter().zip(r.stokes()).enumerate() {
            let [x, y] = g.xy(i);
            let fraction = e.etalon_transmission(e.opd_mm(x, y), g.nm());
            for c in 0..4 {
                assert!((a[c] + b[c] - incident[c]).abs() < 1e-11);
                assert!((a[c] - fraction * incident[c]).abs() < 1e-11);
            }
            if overlap == 0. || length == 0.05 {
                assert!((a[0] - incident[0] / 9.).abs() < 1e-12);
            }
        }
        for (a, b) in t.detector.samples().zip(r.detector.samples()) {
            assert!((a[0] * b[0].conj()).re.abs() < 1e-12);
        }
    }
}

#[test]
fn babinet_complements_converge_to_the_complex_poisson_spot() {
    let mut errors = Vec::new();
    let z = 90.;
    let radius = 0.25;
    let lambda = 0.0005;
    let expected = phasor(z / lambda) * phasor(radius * radius / (2. * lambda * z));
    for n in [64, 128, 256, 512] {
        // Increase the mesh size and window together to keep the sampled
        // Fresnel kernel at its balanced transfer distance.
        let g = Grid::new(n, (lambda * z / n as f64).sqrt(), 500.).unwrap();
        let field = Jones::polarized(Field::generate(g, |_, _| C::from(1.)), 0., 0.);
        let sample = |kind| {
            let e = Experiment {
                kind,
                radius_mm: radius,
                model: Propagation::Fresnel,
                distance_mm: z,
                ..Default::default()
            };
            e.run(&field, &false.into()).unwrap().detector.components()[0].samples()
                [n * (n + 1) / 2]
        };
        let disk = sample(Kind::Poisson);
        let hole = sample(Kind::Airy);
        assert!((disk + hole - phasor(z / lambda)).norm() < 1e-10);
        errors.push((disk - expected).norm());
    }
    assert!(
        errors[3] < 0.025 && errors[3] < 0.25 * errors[0],
        "{errors:?}"
    );
}
