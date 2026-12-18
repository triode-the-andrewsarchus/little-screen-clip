use super::*;
use crate::{
    field::{jones::stokes, phasor},
    illumination::{Profile, Source},
    relay::{
        Model,
        polarized::{Action, Orientation, Pattern},
    },
};

const CYCLE: [C; 4] = [
    C::new(1., 0.),
    C::new(-1., 0.),
    C::new(0., 1.),
    C::new(0.48, -0.61),
];

fn assert_same(samples: &[Contribution], intensity: &[f64], weight: C) {
    assert_eq!(samples.len(), intensity.len());
    for (&s, &expected) in samples.iter().zip(intensity) {
        assert!(
            (s.intensity(weight) - expected).abs() < 1e-10 * (1. + expected),
            "{s:?} {weight} expected {expected}"
        );
        assert!(s.mutual.norm_sqr() <= s.selected * s.remainder * (1. + 1e-12) + 1e-24);
    }
}

#[test]
fn a_single_order_has_constant_intensity_but_creates_moving_fringes_with_the_zero_order() {
    let g = Grid::new(64, 1. / 64., 500.).unwrap();
    let relay = Relay::default();
    let cancel = false.into();
    let input = Field::generate(g, |x, _| C::from(1.) + phasor(5. * x) * 0.5);
    let front = relay.prepare(input, &cancel).unwrap();
    let clear = Field::generate(front.spectrum.grid, |_, _| C::from(1.));
    let detector = relay.finish(&front, clear, 1., &cancel).unwrap();
    let gate = Field::generate(front.spectrum.grid, |x, _| C::from(f64::from(x > 0.)));
    let result = Selection::new(&relay, &gate, &cancel)
        .unwrap()
        .coherent(&front.spectrum, &detector.out)
        .unwrap();
    for (i, &s) in result.iter().enumerate() {
        let [x, _] = detector.out.grid.xy(i);
        assert!((s.selected - 0.25).abs() < 1e-12);
        assert!((s.remainder - 1.).abs() < 1e-12);
        assert!((s.visibility().unwrap() - 0.8).abs() < 1e-12);
        for weight in CYCLE {
            let want = (C::from(1.) + weight * phasor(-5. * x) * 0.5).norm_sqr();
            assert!((s.intensity(weight) - want).abs() < 1e-11);
        }
    }
    assert!(Contribution::default().visibility().is_none());
}

fn object() -> Field {
    Field::generate(Grid::new(32, 0.038, 532.).unwrap(), |x, y| {
        phasor(5. * x - 7. * y) * (-16. * (x * x + y * y)).exp() + 0.35
    })
}

fn screens(grid: Grid) -> (Field, Field) {
    let mask = Field::generate(grid, |x, y| C::from_polar(0.73, 2.8 * x - 3. * y * y));
    let gate = Field::generate(grid, |x, y| C::from((0.67 + x - 0.7 * y).clamp(0., 1.)));
    (mask, gate)
}

fn inserted(mask: &Field, gate: &Field, weight: C) -> Field {
    let mut field = mask.clone();
    for (z, &g) in field.data.iter_mut().zip(&gate.data) {
        *z *= 1. - g + g * weight;
    }
    field
}

#[test]
fn finite_defocused_vector_lens_and_elliptical_analyzer_agree_with_fresh_propagation() {
    let cancel = false.into();
    for model in [
        Model::Ideal,
        Model::Fresnel,
        Model::Angular,
        Model::BandLimited,
    ] {
        let mut relay = Relay {
            model,
            ..Default::default()
        };
        relay.lenses[1].offsets_mm[1] = 2.4;
        let front = relay.prepare(object(), &cancel).unwrap();
        let (mask, gate) = screens(front.spectrum.grid);
        let beam = Jones::polarized(front.spectrum, 24., -15.);
        let pupil = PolarMask {
            action: Action::Reference,
            pattern: Pattern {
                orientation: Orientation::Drawing,
                ..Default::default()
            },
            delay_nm: 115.,
            ..Default::default()
        };
        let full = relay.finish_jones(&beam, &mask, pupil, &cancel).unwrap();
        let axis = Axis {
            angle_deg: 41.,
            ellipticity_deg: -22.,
        };
        let mut select = Selection::new(&relay, &gate, &cancel).unwrap();
        let terms = select.jones(&full.filtered, &full.out, Some(axis)).unwrap();
        for w in CYCLE {
            let m = inserted(&Field::generate(gate.grid, |_, _| C::from(1.)), &gate, w);
            let det = relay
                .finish_jones(&full.filtered, &m, PolarMask::default(), &cancel)
                .unwrap()
                .out;
            let direct: Vec<_> = det
                .samples()
                .map(|v| axis.basis().analyze(stokes(v)))
                .collect();
            assert_same(&terms, &direct, w);
        }
    }
}

#[test]
fn mutual_terms_include_spatially_independent_points_and_distinct_directions() {
    let cancel = false.into();
    let relay = Relay::default();
    let source = Source {
        profile: Profile::Pair,
        radius: 2.,
        azimuth_deg: 37.,
        ..Default::default()
    };
    let front = relay.prepare_lit(object(), source, 1., 0, &cancel).unwrap();
    let (mask, gate) = screens(front.spectrum.grid);
    let mut select = Selection::new(&relay, &gate, &cancel).unwrap();
    for share in [0., 0.43, 1.] {
        let full = relay.finish(&front, mask.clone(), share, &cancel).unwrap();
        let parts = select.mixed(&front, &mask, share, &full.detected).unwrap();
        for w in CYCLE {
            let det = relay
                .finish(&front, inserted(&mask, &gate, w), share, &cancel)
                .unwrap();
            assert_same(&parts, &det.detected, w);
        }
    }
}

#[test]
fn selection_is_downstream_of_both_pupil_axes_for_independent_stokes_points() {
    let cancel = false.into();
    let mut relay = Relay::default();
    relay.lenses[1].focal_mm = 145.;
    let g = object().grid;
    let mut states = vec![[0.; 4]; g.size()];
    states[261] = [1., 0.2, 0.1, 0.6];
    states[592] = [2., -1.7, 0.4, 0.];
    let source = Emitter::new(g, states).unwrap();
    let (mask, gate) = screens(source.spectrum(100.).unwrap().0);
    let pupil = PolarMask {
        action: Action::Complement,
        pattern: Pattern {
            orientation: Orientation::Grating,
            period_mm: 0.5,
            direction_deg: -17.,
            ..Default::default()
        },
        delay_nm: 115.,
        ..Default::default()
    };
    let axis = Axis {
        angle_deg: -63.,
        ellipticity_deg: 32.,
    };
    let readings = |v: Vec<_>| {
        v.into_iter()
            .map(|s| axis.basis().analyze(s))
            .collect::<Vec<_>>()
    };
    let full = readings(
        relay
            .image(&source, &mask, pupil, &cancel)
            .unwrap()
            .detector,
    );
    let parts = Selection::new(&relay, &gate, &cancel)
        .unwrap()
        .emitter(&source, &mask, pupil, Some(axis), &full)
        .unwrap();
    for w in CYCLE {
        let truth = relay
            .selected_image(
                &source,
                &mask,
                pupil,
                |i| 1. - gate.data[i] + gate.data[i] * w,
                &cancel,
            )
            .unwrap();
        assert_same(&parts, &readings(truth), w);
    }
}

#[test]
fn invalid_and_cancelled_selections_are_rejected() {
    let g = object().grid;
    let relay = Relay::default();
    for invalid in [C::from(1.25), C::from(-0.01), C::i()] {
        let bad = Field::generate(g, |_, _| invalid);
        assert!(Selection::new(&relay, &bad, &false.into()).is_err());
    }
    let gate = Field::generate(g, |_, _| C::from(1.));
    assert!(
        Selection::new(&relay, &gate, &true.into())
            .unwrap()
            .coherent(&gate, &gate)
            .is_err()
    );
}
