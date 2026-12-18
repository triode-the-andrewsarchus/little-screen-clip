use super::*;
use crate::{
    field::jones::element,
    mask::{Mask, Preset},
    relay::photograph::Layout,
};

fn tilted() -> Axis {
    Axis {
        angle_deg: 37.,
        ellipticity_deg: -19.,
    }
}

#[test]
fn elliptical_projectors_are_orthogonal_and_reduce_to_linear_waveplates() {
    let g = Grid::new(16, 0.06, 550.).unwrap();
    let base = Field::generate(g, |x, y| C::new(2. * x + y, x - y));
    let mask = Field::generate(g, |_, _| C::from(1.));
    for axis in [
        Axis::default(),
        tilted(),
        Axis {
            angle_deg: -12.,
            ellipticity_deg: 45.,
        },
    ] {
        let polarizer = PolarMask {
            action: Action::Polarizer,
            axis,
            delay_nm: 0.,
            ..Default::default()
        };
        for (angle, chi, intensity) in [
            (axis.angle_deg, axis.ellipticity_deg, 1.),
            (axis.angle_deg - 90., -axis.ellipticity_deg, 0.),
        ] {
            let mut light = Jones::polarized(base.clone(), angle, chi);
            polarizer.filter(&mut light, &mask, &false.into()).unwrap();
            assert!((light.power() / base.power() - intensity).abs() < 1e-12);
        }
    }
    let mut beam = Jones::polarized(base, -16., 27.);
    let initial = beam.clone();
    let retard = PolarMask {
        action: Action::Both,
        axis: Axis {
            angle_deg: 62.,
            ellipticity_deg: 0.,
        },
        delay_nm: 137.5,
        ..Default::default()
    };
    retard.filter(&mut beam, &mask, &false.into()).unwrap();
    for (a, b) in initial.samples().zip(beam.samples()) {
        let expect = element(a, 62., [C::from(1.), C::i()]);
        assert!(
            b.into_iter()
                .zip(expect)
                .all(|(z, e)| (z - e).norm() < 1e-12)
        );
    }
}

#[test]
fn a_clear_reference_and_phase_disk_reveal_the_rejected_dc_as_the_analyzer_rotates() {
    // E = 1 + 0.25 cos(2π q x), diagonal input. The first axis
    // inverts only DC. Sum and difference ports isolate detail and DC.
    let g = Grid::new(64, 0.012, 550.).unwrap();
    let object = Field::generate(g, |x, _| {
        C::from(1. + 0.25 * phasor(5. * x / g.span_mm()).re)
    });
    let relay = Relay::default();
    let cancel = AtomicBool::new(false);
    let front = relay.prepare(object, &cancel).unwrap();
    let spectrum = Jones::polarized(front.spectrum, 45., 0.);
    let mask = Field::generate(spectrum.grid(), |x, y| {
        if x == 0. && y == 0. {
            C::from(-1.)
        } else {
            C::from(1.)
        }
    });
    let pupil = PolarMask {
        action: Action::Reference,
        ..Default::default()
    };
    let frame = relay
        .finish_jones(&spectrum, &mask, pupil, &cancel)
        .unwrap();
    let analyzer = |angle_deg| {
        Axis {
            angle_deg,
            ellipticity_deg: 0.,
        }
        .basis()
    };
    for (i, state) in frame.out.samples().map(stokes).enumerate() {
        let ripple = front.object.samples()[g.opposite(i)].re - 1.;
        assert!((analyzer(45.).analyze(state) - ripple * ripple).abs() < 2e-12);
        assert!((analyzer(-45.).analyze(state) - 1.).abs() < 2e-12);
    }
    assert!((frame.out.power() / spectrum.power() - 1.).abs() < 1e-12);
    assert!((frame.response.unwrap().gain - 1.).abs() < 1e-12);
}

#[test]
fn arbitrary_jones_field_matches_each_independent_component_through_shifted_lenses() {
    let g = Grid::new(64, 0.012, 540.).unwrap();
    let cancel = AtomicBool::new(false);
    let a = Field::generate(g, |x, y| C::new((17. * x + 9. * y).cos(), y));
    let b = Field::generate(g, |x, y| C::new(0.3 * x, (31. * y - 4. * x).sin()));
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
        relay.lenses[1].focal_mm = 133.;
        relay.lenses[1].offsets_mm = [0.21, -0.18];
        relay.lenses[1].radius_mm = 0.32;
        relay.lenses[1].center_mm = [-0.1, 0.07];
        let fronts = [a.clone(), b.clone()].map(|v| relay.prepare(v, &cancel).unwrap());
        let pair = Jones::new(fronts[0].spectrum.clone(), fronts[1].spectrum.clone()).unwrap();
        let mask = Field::generate(pair.grid(), |x, y| phasor(0.15 * x - y) * 0.8);
        let j = relay
            .finish_jones(&pair, &mask, PolarMask::default(), &cancel)
            .unwrap();
        assert_eq!(j.response.is_some(), model == Model::Ideal);
        for (input, output) in fronts.iter().zip(j.out.components()) {
            let r = relay.finish(input, mask.clone(), 1., &cancel).unwrap();
            assert_eq!(output.grid(), r.out.grid());
            for (&p, &q) in r.out.samples().iter().zip(output.samples()) {
                assert!((p - q).norm() < 1e-12, "{model:?} {p} {q}");
            }
        }
    }
}

#[test]
fn native_photo_retains_complex_polarization_before_chromatic_resampling() {
    let layout = Layout::new([25, 17], 1.5).unwrap();
    let g = layout.grid(0.54, 630.).unwrap();
    let mut relay = Relay::default();
    relay.lenses[1].dispersion = 0.09;
    relay.lenses[1].focal_mm = 78.;
    let at = |i: usize| C::new((i as f64).sin(), 0.4);
    let mask = Mask {
        preset: Preset::PhaseContrast,
        radius_mm: 0.12,
        ..Mask::default()
    };
    let cancel = AtomicBool::new(false);
    let light = Source {
        center: [-0.67, 0.18],
        ..Default::default()
    };
    let src = Axis {
        angle_deg: 47.,
        ellipticity_deg: 5.,
    };
    let pupil = PolarMask {
        axis: tilted(),
        action: Action::Reference,
        delay_nm: -32.,
        ..Default::default()
    };
    let beam = Exposure {
        layout,
        grid: g,
        mask: &mask,
        relay: &relay,
        reference_nm: 550.,
        image_mask: None,
        upright: true,
        cancel: &cancel,
    };
    let recorded = beam.jones(light, src, pupil, None, at).unwrap();
    let first = layout.object(g, &cancel, at).unwrap();
    let front = relay.prepare_lit(first, light, 0.54, 0, &cancel).unwrap();
    let mask = mask.raster(&front.spectrum, None, None, &cancel).unwrap();
    let pair = Jones::polarized(front.spectrum, src.angle_deg, src.ellipticity_deg);
    let frame = relay.finish_jones(&pair, &mask, pupil, &cancel).unwrap();
    let states: Vec<_> = frame.out.samples().map(stokes).collect();
    for (i, pixel) in recorded.states.into_iter().enumerate() {
        let index = layout.detector(i, true);
        for (c, value) in pixel.into_iter().enumerate() {
            let target = frame
                .out
                .grid()
                .interpolate(index, beam.ratio(), |j| states[j][c]);
            assert!((value as f64 - target).abs() < 3e-6);
        }
    }
    cancel.store(true, Ordering::Relaxed);
    assert!(beam.jones(light, src, pupil, None, at).is_err());
}
