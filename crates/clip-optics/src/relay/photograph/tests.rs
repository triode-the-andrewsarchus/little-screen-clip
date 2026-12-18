use super::*;

#[test]
fn native_layout_preserves_aspect_and_every_inverted_sample() {
    for size in [
        [19, 10],
        [13, 13],
        [4, 9],
        [67, 44],
        [1, 1],
        [16, 7],
        [15, 20],
        [72, 53],
    ] {
        for padding in [1., 1.25, 2.] {
            let l = Layout::new(size, padding).unwrap();
            let g = l.grid(4., 540.).unwrap();
            let value = |i: usize| C::from_polar((1 + i) as f64, (i as f64) * 0.27);
            let mut f = l.object(g, &false.into(), value).unwrap();
            let original = f.power();
            for i in 0..g.size() {
                assert_eq!(f.data[i], l.source(i).map_or(C::default(), value));
            }
            f.focal_transform(100.).unwrap();
            f.focal_transform(150.).unwrap();
            assert!((f.grid.pitch_mm() / g.pitch_mm() - 1.5).abs() < 1e-12);
            assert!((f.power() / original - 1.).abs() < 2e-13);
            for i in 0..l.pixels() {
                assert_eq!(l.source(l.object_index(i)), Some(i));
                let v = f.data[l.detector(i, true)];
                assert_eq!(v, f.data[l.detector(l.pixels() - 1 - i, false)]);
                assert!(
                    (v.norm() * 1.5 - value(i).norm()).abs() < 1e-9,
                    "{size:?} #{i}"
                );
            }
        }
    }
}

#[test]
fn large_mixed_radix_round_trip_and_frequency_orientation() {
    let l = Layout::new([1068, 513], 1.).unwrap();
    assert_eq!(l.side(), 1080);
    let g = l.grid(8., 532.).unwrap();
    let fx = 17. / g.span_mm();
    let fy = -38. / g.span_mm();
    let mut f = Field::generate(g, |x, y| crate::field::phasor(x * fx + y * fy));
    f.fft(false);
    let dc = g.side() / 2;
    let peak = f.data[(dc - 38) * g.side() + dc + 17];
    assert!((peak - C::from(g.side() as f64)).norm() < 1e-10);
    f.fft(true);
    for (i, &z) in f.data.iter().enumerate() {
        let [x, y] = g.xy(i);
        assert!((z - crate::field::phasor(x * fx + y * fy)).norm() < 1e-11);
    }
}

#[test]
fn reject_excessive_dimensions_and_invalid_or_cancelled_requests() {
    for (size, pad) in [
        ([8000, 6000], 1.1),
        ([0, 100], 1.),
        ([50, 1], f64::NAN),
        ([u32::MAX, 1], 4.),
    ] {
        assert!(Layout::new(size, pad).is_err());
    }
    let l = Layout::new([6000, 4000], 1.).unwrap();
    assert_eq!(l.side(), 6000);
    let l = Layout::new([500, 300], 1.2).unwrap();
    assert!(
        l.object(l.grid(1., 500.).unwrap(), &true.into(), |_| C::from(1.))
            .is_err()
    );
}

#[test]
fn striped_modulation_matches_inspectable_masks_at_partial_tile_edges() {
    use crate::mask::{
        Mask, Preset,
        paint::{Ink, Shape, Stroke},
    };
    let l = Layout::new([83, 44], 1.).unwrap();
    let g = l.grid(2., 650.).unwrap();
    let spectrum = Field::generate(g, |x, y| C::new(x + 0.03, y - 0.049));
    let template = Field::generate(g, |x, y| C::new(y - x, 1.3));
    let mut image = template.clone();
    image.multiply(|_, _| C::from(0.2));
    let cancel = false.into();
    for (preset, _) in Preset::ALL {
        let mut mask = Mask {
            preset,
            ..Default::default()
        };
        for ink in [Ink::Amplitude, Ink::Phase, Ink::Restore] {
            mask.strokes.push(Stroke {
                shape: Shape::Line,
                ink,
                points: vec![[-0.8, -1.], [0.5, 1.1]],
                radius_mm: if ink == Ink::Restore { 0.02 } else { 0.07 },
                amplitude: 0.2,
                ..Default::default()
            });
            let mut f = spectrum.clone();
            let m = mask
                .raster(&spectrum, Some(&template), Some(image.samples()), &cancel)
                .unwrap();
            mask.modulate(&mut f, Some(&template), Some(image.samples()), &cancel)
                .unwrap();
            for (i, &z) in f.samples().iter().enumerate() {
                assert_eq!(z, m.samples()[i] * spectrum.samples()[i]);
            }
            let fixed = mask.fixed(g, Some(image.samples()), &cancel);
            if preset.adaptive() {
                assert!(fixed.is_err());
            } else {
                assert_eq!(fixed.unwrap().samples(), m.samples());
            }
        }
    }
}

fn linear(i: usize) -> C {
    C::from_polar(((i * 23) % 97) as f64 / 150., (i % 12) as f64 * 0.13)
}

#[test]
fn cropped_photographs_match_inspectable_relays_and_chromatic_pitches() {
    use crate::mask::Preset;
    let layout = Layout::new([35, 63], 1.25).unwrap();
    let grid = layout.grid(1.54, 625.).unwrap();
    let cancel = false.into();
    let mut relay = Relay::default();
    relay.lenses[1].dispersion = 0.04;
    relay.lenses[1].focal_mm = 110.;
    let input = layout.object(grid, &cancel, linear).unwrap();
    use crate::illumination::Profile;
    for (model, fraction, profile) in [
        (Model::Ideal, 1., Profile::Point),
        (Model::Ideal, 0., Profile::Point),
        (Model::Ideal, 0.37, Profile::Disk),
        (Model::Fresnel, 1., Profile::Pair),
        (Model::Angular, 1., Profile::Point),
        (Model::BandLimited, 1., Profile::Annulus),
    ] {
        relay.model = model;
        let source = Source {
            profile,
            order: 1,
            ..Default::default()
        };
        let front = relay
            .prepare_lit(input.clone(), source, 1.54, 1 << 20, &cancel)
            .unwrap();
        for preset in [Preset::Vortex, Preset::Knife, Preset::Matched] {
            let mask = Mask {
                preset,
                ..Default::default()
            };
            let patch = Region {
                center_mm: [0.13, 0.09],
                size_mm: [0.3; 2],
            };
            let exposure = Exposure {
                layout,
                grid,
                relay: &relay,
                mask: &mask,
                image_mask: None,
                cancel: &cancel,
                reference_nm: 550.,
                upright: false,
            };
            let mut progress = 0;
            let result =
                exposure.illuminated(source, fraction, Some(patch), linear, || progress += 1);
            if preset.adaptive() && (fraction < 1. || source.extended()) {
                assert!(result.is_err());
                continue;
            }
            let signal = result.unwrap();
            let modes = if fraction == 0. {
                0
            } else {
                source.modes().unwrap().len()
            };
            assert_eq!(progress, modes + usize::from(fraction < 1.));
            let reference = relay.prepare(patch.window(&input, false), &cancel).unwrap();
            let filter = mask
                .raster(&front.spectrum, Some(&reference.spectrum), None, &cancel)
                .unwrap();
            let frame = relay.finish(&front, filter, fraction, &cancel).unwrap();
            for (i, &value) in signal.values.iter().enumerate() {
                let j = layout.detector(i, false);
                let expected = frame
                    .out
                    .grid
                    .interpolate(j, exposure.ratio(), |k| frame.detected[k]);
                assert!(
                    (f64::from(value) - expected).abs() < 3e-7,
                    "{model:?} {preset:?} #{i} {value} ≠ {expected}"
                );
            }
        }
    }
}

#[test]
fn native_mueller_terms_reassemble_before_analyzing_a_rectangular_crop() {
    use super::super::polarized::{Action, Axis, Emitter, PolarMask};
    let layout = Layout::new([29, 17], 1.).unwrap();
    let grid = layout.grid(1.03, 540.).unwrap();
    let cancel = false.into();
    let relay = Relay::default();
    let mask = Mask {
        preset: Preset::BandStop,
        ..Default::default()
    };
    let exposure = Exposure {
        layout,
        grid,
        relay: &relay,
        mask: &mask,
        image_mask: None,
        cancel: &cancel,
        reference_nm: 540.,
        upright: true,
    };
    let source = |i| {
        let z = linear(i);
        [1., z.re, z.im, -0.3]
    };
    let plane = mask
        .fixed(exposure.pupil().unwrap(), None, &cancel)
        .unwrap();
    let emitter = Emitter::new(
        grid,
        (0..grid.size())
            .map(|i| layout.source(i).map_or([0.; 4], source))
            .collect(),
    )
    .unwrap();
    for action in [
        Action::Polarizer,
        Action::Reference,
        Action::Retarder,
        Action::Complement,
        Action::Both,
    ] {
        let element = PolarMask {
            action,
            axis: Axis {
                angle_deg: 28.,
                ellipticity_deg: 14.,
            },
            delay_nm: 97.,
            pattern: if action == Action::Both {
                crate::relay::polarized::Pattern {
                    orientation: crate::relay::polarized::Orientation::Azimuth,
                    ..Default::default()
                }
            } else {
                Default::default()
            },
        };
        let expected = relay.image(&emitter, &plane, element, &cancel).unwrap();
        let cropped = exposure.stokes(element, source).unwrap();
        for (i, p) in cropped.into_iter().enumerate() {
            for (v, want) in p
                .into_iter()
                .zip(expected.detector[layout.detector(i, true)])
            {
                assert!((v as f64 - want).abs() < 1e-6);
            }
        }
    }
    assert!(
        exposure
            .stokes(PolarMask::default(), |_| [0., 1., 0., 0.])
            .is_err()
    );
}
