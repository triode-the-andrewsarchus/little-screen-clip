use super::Shape::*;
use super::*;

const SHAPES: [Shape; 10] = [
    Bell, LowShelf, HighShelf, LowCut, HighCut, Notch, BandPass, Tilt, FlatTilt, AllPass,
];

fn db(design: &Design, hz: f64) -> f64 {
    let (re, im) = design.response(hz);
    20. * re.hypot(im).log10()
}

#[test]
fn upper_octave_tracks_the_analog_prototypes_through_nyquist() {
    let gain = 10_f64.powf(12. / 20.);
    for hz in [8000., 12000., 15000., 18000., 19000., 20000., 22050.] {
        let x: f64 = hz / 18000.;
        let notch = (1. - x * x).powi(2);
        let band = 2. * x * x;
        let h = x.powi(4);
        for (shape, power) in [
            (Bell, (notch + band * gain) / (notch + band / gain)),
            (HighShelf, (1. + h * gain) / (1. + h / gain)),
            (LowShelf, (gain + h) / (1. / gain + h)),
            (HighCut, 1. / (1. + h)),
            (LowCut, h / (1. + h)),
        ] {
            let d = Design::new(shape, 18000., 12., FRAC_1_SQRT_2, 12., 44100.);
            let error = db(&d, hz) - 10. * power.log10();
            assert!(
                error.abs() < 0.6,
                "{shape:?} at {hz} Hz differs by {error} dB"
            );
        }
    }
}

#[test]
fn center_gain_and_reciprocity_hold_at_steep_slopes() {
    for slope in [12., 24., 36., 48., 60., 72., 84., 96.] {
        for (shape, center) in [(Bell, 24.), (HighShelf, 12.), (LowShelf, 12.), (Tilt, 0.)] {
            let a = Design::new(shape, 17000., 24., 0.707, slope, 48000.);
            let b = Design::new(shape, 17000., -24., 0.707, slope, 48000.);
            assert!((db(&a, 17000.) - center).abs() < 1e-8);
            for hz in [0., 3000., 17000., 21900., 24000.] {
                assert!((db(&a, hz) + db(&b, hz)).abs() < 1e-8);
            }
        }
        let cut = Design::new(HighCut, 2000., 0., 0.707, slope, 48000.);
        assert!((db(&cut, 2000.) + 10. * 2_f64.log10()).abs() < 1e-8);
        assert!((db(&cut, 8000.) - db(&cut, 4000.) + slope).abs() < 1.);
    }
}

#[test]
fn lattice_impulse_matches_the_complex_response() {
    for shape in SHAPES {
        for slope in [6., 12., 48., 96.] {
            let design = Design::new(shape, 6500., 11., 1.25, slope, 48000.);
            let mut filter = Filter::new(&design);
            let hz = 7600.;
            let (mut re, mut im) = (0., 0.);
            for n in 0..8192 {
                let sample = filter.sample(if n == 0 { 1. } else { 0. });
                let w = 2. * PI * hz * n as f64 / 48000.;
                re += w.cos() * sample;
                im -= w.sin() * sample;
            }
            let (r, i) = design.response(hz);
            assert!((r - re).hypot(i - im) < 1e-9, "{shape:?} {slope}");
        }
    }
}

#[test]
fn extreme_inputs_leave_stable_sections() {
    for shape in SHAPES {
        for slope in [6., 12., 24., 48., 84., 96.] {
            for q in [0.025, 0.707, 100.] {
                for gain in [-48., 0., 48.] {
                    for hz in [0., 10., 22000., 22049., 22050., f64::NAN] {
                        let design = Design::new(shape, hz, gain, q, slope, 44100.);
                        for s in &design.sections[..design.count] {
                            assert!(s.den.dc > 0. && s.den.ny > 0. && s.den.mid > 0.);
                            assert!(s.lattice().iter().all(|x| x.is_finite()));
                        }
                        let mut filter = Filter::new(&design);
                        for n in 0..128 {
                            let out = filter.sample(if n == 0 { 1. } else { 0. });
                            assert!(out.abs() < 1e5, "{shape:?} {slope} {q} {gain} {hz}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn repeated_updates_keep_history_and_complete_the_transition() {
    let a = Design::new(HighCut, 5000., 0., 0.707, 96., 48000.);
    let b = Design::new(LowCut, 500., 0., 0.707, 12., 48000.);
    let mut filter = Filter::new(&a);
    filter.sample(1.);
    filter.update(&b);
    assert_ne!(filter.sample(0.), 0.);
    for _ in 1..24 {
        filter.update(&b);
        filter.sample(0.);
    }
    assert_eq!(filter.remaining, 0);
    assert_eq!(filter.active, b.count);
}

#[test]
fn rapid_sweeps_preserve_bounded_pass_and_stop_bands() {
    for shape in [Notch, BandPass, AllPass] {
        let mut filter = Filter::new(&Design::new(shape, 1000., 0., 1., 96., 48000.));
        for n in 0..400 {
            let hz = 20. * 1200_f64.powf(((n * 67) % 101) as f64 / 100.);
            let q = [0.025, 100., 0.1, 1.][n % 4];
            filter.update(&Design::new(shape, hz, 0., q, 96., 48000.));
            for k in 0..48 {
                let out = filter.sample(((48 * n + k) as f64 * 0.27).sin());
                assert!(out.abs() < 5., "{shape:?} {hz} {q} {out}");
            }
        }
    }
}
