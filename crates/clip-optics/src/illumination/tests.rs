use super::*;

#[test]
fn quadratures_are_positive_normalized_and_have_the_expected_angular_moments() {
    for (profile, second) in [
        (Profile::Point, 0.),
        (Profile::Pair, 1.),
        (Profile::Disk, 0.5),
        (Profile::Annulus, 0.5 * (1. + 0.75 * 0.75)),
        (Profile::Gaussian, 2.),
    ] {
        for order in 1..=7 {
            let s = Source {
                profile,
                order,
                radius: 2.,
                center: [0.2, -3.1],
                azimuth_deg: 35.,
                ..Source::default()
            };
            let modes = s.modes().unwrap();
            let mut variance = 0.;
            let mut center = [0.; 2];
            for m in modes {
                assert!(m.weight > 0.);
                for (k, v) in center.iter_mut().enumerate() {
                    let x = (m.direction[k] * 1000. - s.center[k]) / s.radius;
                    *v += x * m.weight;
                    variance += x * x * m.weight;
                }
            }
            assert!(center.iter().all(|x| x.abs() < 1e-13));
            assert!((s.coherence([0., 0.], 550.).unwrap().re - 1.).abs() < 1e-14);
            assert!((variance - second).abs() < 1e-12);
        }
    }
}

#[test]
fn disk_annulus_pair_and_gaussian_match_analytic_mutual_intensities() {
    // At k d NA = 2, the unit disk gives 2 J1(2)/2 and a thin
    // annulus gives J0(2). Two antipodal points give cos(2).
    let nm = 530.;
    let d = 2. * nm * 1e-6 / (TAU * 0.001);
    for (profile, want) in [
        (Profile::Disk, 0.5767248077568734),
        (Profile::Annulus, 0.22389077914123567),
        (Profile::Pair, 2f64.cos()),
        (Profile::Gaussian, (-2f64).exp()),
    ] {
        let mut source = Source {
            profile,
            radius: 1.,
            inner: 1.,
            order: 7,
            ..Default::default()
        };
        let v = source.coherence([d, 0.], nm).unwrap();
        assert!((v - C::from(want)).norm() < 2e-10, "{profile:?}: {v}");
        source.center = [0.3, -0.2];
        let offset = source.coherence([d, 0.], nm).unwrap();
        assert!((offset - v * C::from_polar(1., 0.6)).norm() < 1e-12);
    }
}

#[test]
fn tilt_maps_to_the_physical_frequency_in_a_focal_plane() {
    let g = Grid::new(128, 0.005, 500.).unwrap();
    let f = 100.;
    let mut object = Field::generate(g, |_, _| C::from(1.));
    let mode = Mode {
        direction: [0.00625, -0.0125],
        weight: 1.,
    };
    mode.illuminate(&mut object);
    object.focal_transform(f).unwrap();
    let at = (64 - 16) * 128 + 64 + 8;
    let [x, y] = object.grid().xy(at);
    assert!((x - 0.625).abs() < 1e-12 && (y + 1.25).abs() < 1e-12);
    let power = object.samples()[at].norm_sqr() * object.grid().pitch_mm().powi(2);
    assert!((power - g.span_mm().powi(2)).abs() < 1e-10);
    let source = Source {
        center: [220., 0.],
        ..Default::default()
    };
    assert!(
        source
            .warnings(g, g.span_mm(), &source.modes().unwrap())
            .iter()
            .any(|m| m.contains("Nyquist"))
    );
}

#[test]
fn radiometric_mixture_accounts_for_every_exposure_and_skips_inactive_directions() {
    let mut source = Source {
        profile: Profile::Pair,
        ..Source::default()
    };
    for (share, count) in [(0., 1), (0.25, 3), (1., 2)] {
        let plan = source.mixture(share).unwrap();
        assert_eq!(plan.exposures(), count);
        let total = plan.directions.iter().map(|m| m.weight).sum::<f64>() + plan.independent;
        assert_eq!(total, 1.);
    }
    assert!(source.mixture(f64::NAN).is_err());
    source.profile = Profile::Gaussian;
    source.radius = 500.;
    assert!(source.mixture(1.).is_err());
    assert_eq!(source.mixture(0.).unwrap().exposures(), 1);
}
