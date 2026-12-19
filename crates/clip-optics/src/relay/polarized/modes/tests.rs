use super::*;
use crate::{
    illumination::{Profile, Source},
    mask::{Mask, Preset},
    relay::{
        contribution::{Ensemble, Selection},
        photograph::Layout,
    },
};

fn pair() -> Source {
    Source {
        profile: Profile::Pair,
        radius: 3. * 0.55 / 0.8,
        ..Default::default()
    }
}

fn close(a: Stokes, b: Stokes, eps: f64) {
    for (x, y) in a.into_iter().zip(b) {
        assert!((x - y).abs() < eps, "{a:?} vs {b:?}");
    }
}

#[test]
fn polarized_angular_stop_averages_independent_directions_without_false_fringes() {
    let g = Grid::new(32, 0.025, 550.).unwrap();
    let relay = Relay::default();
    let cancel = false.into();
    let input = Field::generate(g, |_, _| C::from(1.));
    let front = relay.prepare_lit(input, pair(), 0.8, 0, &cancel).unwrap();
    let mask = Field::generate(front.spectrum.grid(), |x, _| C::from(f64::from(x > 0.)));
    let plate = PolarMask {
        action: Action::Reference,
        delay_nm: 137.5,
        ..Default::default()
    };
    for degree in [0., 0.25, 0.7, 1.] {
        let launch = Launch {
            axis: Axis {
                angle_deg: 45.,
                ellipticity_deg: 0.,
            },
            degree,
            share: 1.,
        };
        let modes = Modes {
            primary: &front,
            partner: None,
            launch,
        };
        let a = relay.average_jones(modes, &mask, plate, &cancel).unwrap();
        // Both directions transmit P. Only the positive order transmits S.
        // The relative quarter-wave delay turns the surviving U into V.
        for &v in &a.detector {
            close(v, [0.75, -0.25, 0., 0.5 * degree], 1e-11);
        }
        let sum = a.spectrum.iter().map(|s| s[0]).sum::<f64>() * mask.grid().pitch_mm().powi(2);
        assert!((sum - 0.64).abs() < 1e-12);
        let selection = Selection::new(&relay, &mask, &cancel).unwrap();
        let values = selection
            .polarized(
                Ensemble::Angular(modes),
                &mask,
                plate,
                None,
                &vec![0.75; g.size()],
            )
            .unwrap();
        for value in values {
            assert!((value.selected - 0.5).abs() < 1e-11);
            assert!((value.remainder - 0.25).abs() < 1e-11);
            assert!(value.mutual.norm() < 1e-11);
        }
    }
}

fn pupil() -> PolarMask {
    PolarMask {
        axis: Axis {
            angle_deg: 28.,
            ellipticity_deg: -11.,
        },
        pattern: Pattern {
            orientation: Orientation::Azimuth,
            order: -3,
            center_mm: [-0.011, 0.003],
            ..Default::default()
        },
        delay_nm: 116.,
        action: Action::Reference,
    }
}

#[test]
fn independent_jones_tilts_match_separate_complex_field_calculations() {
    let g = Grid::new(32, 0.025, 550.).unwrap();
    let cancel = false.into();
    let a = Field::generate(g, |x, y| C::new(1. + x + y, x * y));
    let b = Field::generate(g, |x, y| C::new(y.atan2(x).cos(), 1. - x));
    for model in Model::ALL {
        let relay = Relay {
            model,
            ..Default::default()
        };
        let make = |f: Field, budget| relay.prepare_lit(f, pair(), 0.8, budget, &cancel).unwrap();
        let first = make(a.clone(), 0);
        let partner = make(b.clone(), 1 << 20);
        let mask = Field::generate(first.spectrum.grid(), |x, y| {
            phasor(2.1 * x + 0.4 * y) * 0.8
        });
        let light = Modes {
            primary: &first,
            partner: Some(&partner),
            launch: Launch::default(),
        };
        let avg = relay.average_jones(light, &mask, pupil(), &cancel).unwrap();
        let mut expected = vec![[0.; 4]; g.size()];
        for m in pair().modes().unwrap() {
            let tilt = |mut field: Field| {
                m.illuminate(&mut field);
                relay.prepare(field, &cancel).unwrap().spectrum
            };
            let spectrum = Jones::new(tilt(a.clone()), tilt(b.clone())).unwrap();
            let frame = relay
                .finish_jones(&spectrum, &mask, pupil(), &cancel)
                .unwrap();
            for (dst, state) in expected.iter_mut().zip(frame.out.samples().map(stokes)) {
                for k in 0..4 {
                    dst[k] += m.weight * state[k];
                }
            }
        }
        assert_eq!(avg.response.is_some(), model == Model::Ideal);
        for (&measured, reference) in avg.detector.iter().zip(expected) {
            close(measured, reference, 1e-10);
        }
        let mut incompatible = light;
        incompatible.launch.degree = 0.4;
        assert!(
            relay
                .average_jones(incompatible, &mask, pupil(), &cancel)
                .is_err()
        );
    }
}

#[test]
fn original_pixel_angular_and_independent_terms_match_padded_preview_on_the_same_detector() {
    let layout = Layout::new([19, 27], 1.3).unwrap();
    let g = layout.grid(0.8, 550.).unwrap();
    let mask = Mask {
        preset: Preset::PhaseContrast,
        radius_mm: 0.09,
        ..Mask::default()
    };
    let cancel = false.into();
    let object = |i: usize| C::new(0.2 + (i % 13) as f64 / 15., 0.4 * (i as f64).cos());
    let axis = Axis {
        angle_deg: -18.,
        ellipticity_deg: 24.,
    };
    for (model, share) in [
        (Model::Ideal, 0.),
        (Model::Ideal, 0.4),
        (Model::Fresnel, 1.),
    ] {
        let relay = Relay {
            model,
            ..Default::default()
        };
        let launch = Launch {
            axis,
            degree: 0.57,
            share,
        };
        let beam = Exposure {
            layout,
            grid: g,
            relay: &relay,
            mask: &mask,
            image_mask: None,
            cancel: &cancel,
            reference_nm: 550.,
            upright: true,
        };
        let mut count = 0;
        let native = beam
            .jones_modes(pair(), launch, pupil(), None, object, || count += 1)
            .unwrap();
        assert_eq!(count, pair().mixture(share).unwrap().exposures());
        let primary = relay
            .prepare_lit(
                layout.object(g, &cancel, object).unwrap(),
                pair(),
                0.8,
                1 << 20,
                &cancel,
            )
            .unwrap();
        let modes = Modes {
            primary: &primary,
            partner: None,
            launch,
        };
        let m = mask.fixed(beam.pupil().unwrap(), None, &cancel).unwrap();
        let avg = relay.average_jones(modes, &m, pupil(), &cancel).unwrap();
        for (i, v) in native.states.iter().enumerate() {
            close(
                v.map(f64::from),
                avg.detector[layout.detector(i, true)],
                2e-6,
            );
        }
    }
}
