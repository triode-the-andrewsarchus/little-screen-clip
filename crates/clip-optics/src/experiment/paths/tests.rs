use super::*;
use std::f64::consts::TAU;

static GO: AtomicBool = AtomicBool::new(false);

fn grid() -> Grid {
    Grid::new(64, 0.01, 500.).unwrap()
}
fn wave(z: C, axis: f64, ellip: f64) -> Jones {
    Jones::polarized(Field::generate(grid(), |_, _| z), axis, ellip)
}

#[test]
fn offset_uses_zero_extension_and_subpixel_phase_preserves_a_gaussian() {
    let mut a = Jones::polarized(
        Field::generate(grid(), |x, y| {
            phasor(x * 10. + y * 3.) * (-(y / 0.05).powi(2)).exp()
        }),
        31.,
        24.,
    );
    let initial = a.clone();
    for offset in [0.0034, -0.0111, 0.0077] {
        a.translate_y(offset).unwrap();
    }
    for (x, y) in a.samples().zip(initial.samples()) {
        for (v, w) in x.into_iter().zip(y) {
            assert!((v - w).norm() < 1e-11);
        }
    }
    let mut line = wave(C::from(1.), 0., 0.);
    for (offset, bright_rows) in [(0.02, 62), (-0.05, 59), (0.64, 0)] {
        line.translate_y(offset).unwrap();
        let count = line.samples().filter(|v| v[0].re == 1.).count();
        assert_eq!(count, bright_rows * 64);
    }
}

#[test]
fn reflection_flips_height_and_handedness_twice_recovers_every_sample() {
    let mut beam = Jones::polarized(Field::generate(grid(), |x, y| C::new(x, y + 0.1)), 25., 42.);
    let before = beam.clone();
    let reflection = [C::from(-1.), C::from(1.)];
    beam.fold(reflection);
    assert_eq!(beam.power(), before.power());
    let old = before.samples().collect::<Vec<_>>();
    for (i, [s, p]) in beam.samples().enumerate() {
        let [a, b] = old[(64 - i / 64) % 64 * 64 + i % 64];
        assert_eq!([s, p], [-a, b]);
    }
    beam.fold(reflection);
    assert!(before.samples().eq(beam.samples()));
}

#[test]
fn tilted_paths_set_fringe_spacing_and_report_nyquist_for_the_difference() {
    let a = Projection::default();
    let b = Projection {
        offset_mm: 0.02,
        slope: 0.005,
        ..a
    };
    let mut field = wave(C::from(0.5), 0., 0.);
    b.register(&mut field).unwrap();
    let source = wave(C::from(0.5), 0., 0.);
    let obs = Coherence::default()
        .detect(vec![(a, source), (b, field)], 0, &GO)
        .unwrap();
    assert!(obs.ensemble.is_none() && obs.warnings.is_empty());
    for row in 2..64 {
        let measured = obs.detector.samples().nth(row * 64).unwrap()[0].norm_sqr();
        let expected = 0.5 + 0.5 * (TAU * (row as f64 - 34.) / 10.).cos();
        assert!((measured - expected).abs() < 1e-11);
    }
    let g = Grid::new(32, 0.02, 500.).unwrap();
    let beams = [-0.007, 0.007].map(|slope| {
        let beam = Jones::polarized(Field::generate(g, |_, _| C::from(1.)), 0., 0.);
        (Projection { slope, ..a }, beam)
    });
    let result = Coherence::default().detect(beams.into(), 0, &GO).unwrap();
    assert!(result.warnings.iter().any(|s| s.contains("Nyquist")));
}

#[test]
fn three_elliptical_arms_match_pairwise_stokes_and_orthogonal_paths_lose_contrast() {
    let coherence = Coherence {
        length_um: 22.,
        overlap: 0.81,
    };
    let paths =
        [(0., 12., 35.), (0.013, 63., -3.), (0.027, 71., 24.)].map(|(length_mm, axis, ellip)| {
            (
                Projection {
                    length_mm,
                    ..Default::default()
                },
                wave(phasor(length_mm / 0.000507), axis, ellip),
            )
        });
    let mut expected = [0.; 4];
    for (i, (a, u)) in paths.iter().enumerate() {
        let x = u.samples().next().unwrap();
        let one = jones::stokes(x);
        for k in 0..4 {
            expected[k] += one[k];
        }
        for (b, v) in &paths[..i] {
            let y = v.samples().next().unwrap();
            let both = jones::stokes([x[0] + y[0], x[1] + y[1]]);
            let gamma = 0.81 * (-0.5 * ((a.length_mm - b.length_mm) / 0.022).powi(2)).exp();
            for k in 0..4 {
                expected[k] += gamma * (both[k] - one[k] - jones::stokes(y)[k]);
            }
        }
    }
    let shifted = coherence.detect(paths.clone().into(), 2, &GO).unwrap();
    assert!(shifted.intermediate.samples().eq(paths[2].1.samples()));
    assert!(shifted.second.unwrap().samples().eq(paths[0].1.samples()));
    let obs = coherence.detect(paths.into(), 0, &GO).unwrap();
    assert!(obs.detector.samples().eq(shifted.detector.samples()));
    assert_eq!(obs.ensemble, shifted.ensemble);
    for (a, b) in obs.ensemble.unwrap()[0].into_iter().zip(expected) {
        assert!((a - b).abs() < 1e-12);
    }
    for phase in [0., 0.25, 0.5, 0.75] {
        let arms = vec![
            (Projection::default(), wave(C::from(1.), 0., 0.)),
            (Projection::default(), wave(phasor(phase), 90., 0.)),
        ];
        let obs = coherence.detect(arms, 0, &GO).unwrap();
        assert!((obs.stokes()[0][0] - 2.).abs() < 1e-12);
    }
}
