use super::super::Analyzer;
use super::*;

fn fits(bracket: &[Analyzer], full: bool) -> [Fit; 3] {
    [0, 1, 2].map(|c| Fit::prepare(bracket, c, full).unwrap())
}

fn sequence() -> [Analyzer; 6] {
    std::array::from_fn(|i| {
        let mut a = Analyzer::linear((i % 4) as f64 * 45.);
        if i >= 4 {
            a.angle = if i == 4 { 0. } else { 90. };
            a.axis = 45.;
            a.delay = [87., 93., 95.];
        }
        a.exposure = 0.93 - i as f64 * 0.05;
        a.transmission = 0.91 + i as f64 * 0.015;
        a.black = [0.03, 0.02, 0.01];
        a.leakage = 0.005 + 0.002 * i as f64;
        a
    })
}

fn texture(x: f64, y: f64) -> f64 {
    0.6 + 0.12 * (x * 0.37 + y * 0.12).sin()
        + 0.13 * (y * 0.48).sin()
        + 0.06 * (y * 0.52 - x * 0.27).cos()
}

fn scene(f: impl Fn(usize, f64, f64) -> f64 + Sync) -> Map {
    let instrument = sequence();
    let gain = [1., 0.93, 1.17, 0.89, 1.07, 1.05];
    let sample = |k: usize, x: u32, y: u32| {
        let (x, y) = (f64::from(x), f64::from(y));
        let i = f(k, x, y);
        let stokes = [
            i,
            i * 0.45 * (x * 0.3).cos(),
            i * 0.4 * (y * 0.35).sin(),
            i * 0.35,
        ];
        [0, 1, 2].map(|c| instrument[k].predict(c, stokes) as f32 / gain[k])
    };
    estimate(
        [96, 80],
        &fits(&instrument, true),
        &gain,
        1.,
        0.001,
        sample,
        &false.into(),
    )
    .unwrap()
    .unwrap()
}

#[test]
fn calibrated_complements_recover_total_light_without_reusing_shots() {
    let instrument = sequence();
    let sets = groups::independent(&fits(&instrument, true), &[1.; 6]);
    assert_eq!(sets.len(), 3);
    let stokes = [1., 0.13, 0.25, -0.81];
    let at = |k: usize| [0, 1, 2].map(|c| instrument[k].predict(c, stokes) as f32);
    for (g, idx) in sets.iter().zip([[0, 2], [1, 3], [4, 5]]) {
        assert_eq!(g.slots, idx);
        assert!((g.read(at, 2.) - 1.).abs() < 1e-6);
    }
    let irregular = [0., 51., 115., 18., 83., 152.].map(Analyzer::linear);
    let sets = groups::independent(&fits(&irregular, false), &[1.; 6]);
    assert_eq!(sets.len(), 2);
    for g in sets {
        let at = |k: usize| [0, 1, 2].map(|c| irregular[k].predict(c, stokes) as f32);
        assert!((g.read(at, 2.) - 1.).abs() < 1e-6);
    }
}

#[test]
fn known_displacement_is_local_and_separate_from_exposure_drift() {
    for [dx, dy] in [[0.63, -0.46], [-1.15, 0.52]] {
        let map = scene(|k, x, y| {
            if k >= 4 && x > 40. {
                1.08 * texture(x - dx, y - dy) + 0.013
            } else {
                texture(x, y)
            }
        });
        for (x, y) in [(62, 26), (74, 44), (72, 61)] {
            let (a, b, finding) = map.at(x, y).unwrap();
            let Finding::Shift { pixels, explained } = finding else {
                panic!("missed ({dx},{dy}) at ({x},{y}): {finding:?}");
            };
            assert_eq!((a, b), ([0, 2].as_slice(), [4, 5].as_slice()));
            let error = (f64::from(pixels[0]) - dx).hypot(f64::from(pixels[1]) - dy);
            assert!(
                error < 0.09 && explained > 0.98,
                "{finding:?} · error {error}"
            );
            for x in [16, 20, 24, 28] {
                assert_eq!(map.at(x, y).unwrap().2, Finding::Quiet);
            }
        }
    }
}

#[test]
fn stationary_polarized_texture_and_brightness_drift_are_not_motion() {
    let map = scene(|k, x, y| {
        let value = texture(x, y);
        if matches!(k, 1 | 3) {
            0.93 * value + 0.045
        } else {
            value
        }
    });
    for cell in map.cells {
        assert!(matches!(cell.finding, Finding::Unknown | Finding::Quiet));
    }
}

#[test]
fn saturation_darkness_and_aperture_ambiguity_are_unknown() {
    for value in [0., 3., -1.] {
        let map = scene(|_, x, _| {
            if value >= 0. {
                value
            } else {
                0.6 + 0.23 * (0.8 * x).sin()
            }
        });
        assert_eq!(map.at(28, 36).unwrap().2, Finding::Unknown);
        assert!(map.at(96, 80).is_none());
    }
}

#[test]
fn unobservable_or_cancelled_stacks_never_claim_stability() {
    let instrument = [0., 45., 90., 135.].map(Analyzer::linear);
    let run = |count: usize, cancel| {
        estimate(
            [32, 32],
            &fits(&instrument[..count], false),
            &vec![1.; count],
            1.,
            0.01,
            |_, _, _| [0.; 3],
            &AtomicBool::new(cancel),
        )
    };
    assert!(run(3, false).unwrap().is_none());
    assert!(run(4, true).is_err());
    let unpaired = [0., 27., 62., 104.].map(Analyzer::linear);
    assert!(groups::independent(&fits(&unpaired, false), &[1.; 4]).is_empty());
}
