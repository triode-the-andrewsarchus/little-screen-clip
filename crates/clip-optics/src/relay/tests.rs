use super::*;
use crate::{
    field::{Grid, phasor},
    mask::{
        Mask, Preset,
        paint::{Ink, Shape, Stroke},
    },
};
use std::f64::consts::TAU;

fn object(n: usize) -> Field {
    let g = Grid::new(n, 1. / n as f64, 500.).unwrap();
    Field::generate(g, |x, y| {
        C::from(1. + 0.5 * (TAU * 8. * x).cos() + 0.25 * (TAU * 19. * y).sin())
    })
}
fn run(relay: Relay, obj: Field, mask: &Mask, coherence: f64) -> Frame {
    let cancel = false.into();
    let front = relay.prepare(obj, &cancel).unwrap();
    let m = mask.raster(&front.spectrum, None, None, &cancel).unwrap();
    relay.finish(&front, m, coherence, &cancel).unwrap()
}

#[test]
fn coherent_and_incoherent_clear_4f_return_the_inverted_object() {
    let mut relay = Relay::default();
    relay.lenses[1].focal_mm = 160.;
    let a = object(128);
    for coherence in [0., 0.3, 1.] {
        let frame = run(relay, a.clone(), &Mask::default(), coherence);
        for (i, &v) in frame.detected.iter().enumerate() {
            let wanted = a.data[a.grid.opposite(i)].norm_sqr() / 1.6f64.powi(2);
            assert!((v - wanted).abs() < 1e-12);
        }
    }
}

#[test]
fn physical_notch_recovers_orthogonal_texture_and_changes_with_wavelength() {
    let obj = object(128);
    let r = Region {
        center_mm: [0.05, 0.],
        size_mm: [0.75, 0.85],
    };
    let peaks = r.peaks(&obj);
    assert_eq!(peaks.len(), 2, "{peaks:?}");
    let [fx, fy] = peaks[0].frequency;
    let [fx2, fy2] = peaks[1].frequency;
    assert!(fx2.abs() < 0.01 && (fy2 - 19.).abs() < 0.01, "{peaks:?}");
    assert!((peaks[1].relative_power - 0.25).abs() < 1e-3);
    assert!((fx - 8.).abs() < 0.01 && fy.abs() < 0.01);
    let mut mask = Mask::default();
    mask.select_peak([fx * 0.05, fy * 0.05], 0.07, true);
    let frame = run(Relay::default(), obj, &mask, 1.);
    for (i, v) in frame.detected.iter().enumerate() {
        let [_, y] = frame.out.grid.xy(i);
        let want = (1. - 0.25 * (TAU * 19. * y).sin()).powi(2);
        assert!((v - want).abs() < 2e-12);
    }
    let mut red = object(128);
    red.grid = Grid::new(128, 1. / 128., 650.).unwrap();
    let frame = run(Relay::default(), red.clone(), &mask, 1.);
    assert!((frame.out.power() - red.power()).abs() < 1e-10);
}

#[test]
fn low_pass_high_pass_and_first_derivative_obey_coherent_transfer() {
    let obj = object(128);
    for (preset, amplitude) in [
        (Preset::LowPass, 1.),
        (Preset::HighPass, 0.15625),
        (Preset::Derivative, 0.125),
    ] {
        let mask = Mask {
            preset,
            radius_mm: if preset == Preset::Derivative {
                0.4
            } else {
                0.12
            },
            ..Default::default()
        };
        let frame = run(Relay::default(), obj.clone(), &mask, 1.);
        assert!((frame.out.power() - amplitude).abs() < 1e-10, "{preset:?}");
    }
}

#[test]
fn all_presets_are_finite_and_passive() {
    for (preset, _) in Preset::ALL {
        let obj = object(64);
        let power = obj.power();
        let frame = run(
            Relay::default(),
            obj,
            &Mask {
                preset,
                ..Default::default()
            },
            1.,
        );
        assert!(frame.out.power() <= power + 1e-12, "{preset:?}");
    }
}

#[test]
fn zero_opd_four_step_fresnel_relay_agrees_with_analytic_solution() {
    let n = 128;
    let pitch = (0.0005 * 100. / n as f64).sqrt();
    let g = Grid::new(n, pitch, 500.).unwrap();
    let obj = Field::generate(g, |x, y| {
        C::from((-((x - 0.1).powi(2) + (y + 0.1).powi(2)) / 0.02).exp())
    });
    let mut relay = Relay {
        model: Model::Fresnel,
        ..Default::default()
    };
    relay.lenses.iter_mut().for_each(|l| l.radius_mm = 10.);
    let a = run(relay, obj.clone(), &Mask::default(), 1.);
    let b = run(Relay::default(), obj.clone(), &Mask::default(), 1.);
    let rms = a
        .out
        .data
        .iter()
        .zip(&b.out.data)
        .map(|(a, b)| (a - b).norm_sqr())
        .sum::<f64>()
        .sqrt();
    assert!(rms < 1e-8, "{rms}");
    relay.lenses[1].offsets_mm[1] = 30.;
    let c = run(relay, obj, &Mask::default(), 1.);
    assert!(
        c.detected
            .iter()
            .zip(&b.detected)
            .any(|(a, b)| (a - b).abs() > 0.01)
    );
}

#[test]
fn brushes_and_polygons_erase_back_to_the_procedural_mask() {
    let obj = object(64);
    for shape in [
        Shape::Brush,
        Shape::Disk,
        Shape::Rectangle,
        Shape::Line,
        Shape::Polygon,
    ] {
        let mut stroke = Stroke {
            shape,
            radius_mm: 0.08,
            points: vec![[0.1, 0.1], [0.2, 0.2]],
            ..Default::default()
        };
        if shape == Shape::Polygon {
            stroke.points = vec![[0.1, 0.1], [0.25, 0.1], [0.15, 0.25]];
        }
        let mut mask = Mask {
            strokes: vec![stroke.clone()],
            ..Default::default()
        };
        let index = 42 * 64 + 42;
        let plane = mask.raster(&obj, None, None, &false.into()).unwrap();
        for j in [index, obj.grid.opposite(index)] {
            assert_eq!(plane.data[j].norm(), 0., "{shape:?}");
        }
        stroke.ink = Ink::Restore;
        mask.strokes.push(stroke);
        let plane = mask.raster(&obj, None, None, &false.into()).unwrap();
        assert_eq!(plane.data[index], C::from(1.));
    }
}

#[test]
fn phase_brush_enforces_conjugate_symmetry_for_real_reconstructions() {
    let obj = object(128);
    let mask = Mask {
        strokes: vec![Stroke {
            points: vec![[0.17, 0.1]],
            ink: Ink::Phase,
            ..Default::default()
        }],
        ..Default::default()
    };
    let plane = mask.raster(&obj, None, None, &false.into()).unwrap();
    for (i, z) in plane.data.iter().enumerate() {
        assert_eq!(*z, plane.data[obj.grid.opposite(i)].conj());
    }
}

#[test]
fn feathered_phase_is_lossless_and_conjugate_even_across_the_origin() {
    let field = object(64);
    let mask = Mask {
        strokes: vec![Stroke {
            shape: Shape::Disk,
            ink: Ink::Phase,
            radius_mm: 0.2,
            points: vec![[0., 0.]],
            feather_mm: 0.1,
            phase_deg: 116.,
            ..Default::default()
        }],
        ..Default::default()
    };
    let h = mask.raster(&field, None, None, &false.into()).unwrap();
    for (i, v) in h.samples().iter().enumerate() {
        assert!((v.norm() - 1.).abs() < 1e-12);
        assert!((v.conj() - h.samples()[h.grid.opposite(i)]).norm() < 1e-12);
    }
}

#[test]
fn opposite_source_directions_obey_knife_edge_and_shift_the_fourier_peaks() {
    use crate::illumination::{Profile, Source};
    let cancel = false.into();
    let g = Grid::new(64, 1. / 64., 500.).unwrap();
    let object = Field::generate(g, |_, _| C::from(1.));
    let relay = Relay::default();
    let source = Source {
        profile: Profile::Pair,
        radius: 4.,
        ..Default::default()
    };
    let input = relay.prepare_lit(object, source, 1., 0, &cancel).unwrap();
    let mut mask = Mask {
        preset: Preset::Knife,
        feather_mm: 0.,
        ..Default::default()
    };
    for angle in [0., 180.] {
        mask.angle_deg = angle;
        let m = mask.fixed(input.spectrum.grid(), None, &cancel).unwrap();
        let image = relay.finish(&input, m, 1., &cancel).unwrap();
        assert!(image.detected.iter().all(|v| (v - 0.5).abs() < 1e-12));
        let f = image.rms_spectrum.unwrap();
        for k in [24, 40] {
            let v = f.samples()[32 * 64 + k];
            assert!((v.norm_sqr() * f.grid().pitch_mm().powi(2) - 0.5).abs() < 1e-12);
        }
    }
}

#[test]
fn partial_coherence_cache_and_streaming_agree_for_a_finite_decentered_relay() {
    use crate::illumination::{Profile, Source};
    let source = Source {
        profile: Profile::Disk,
        radius: 0.5,
        order: 2,
        ..Default::default()
    };
    let cancel = false.into();
    let mut relay = Relay {
        model: Model::Fresnel,
        ..Default::default()
    };
    relay.lenses[1].center_mm = [0.1, -0.17];
    relay.lenses[0].radius_mm = 0.28;
    let compute = |budget| {
        let front = relay
            .prepare_lit(object(64), source, 1., budget, &cancel)
            .unwrap();
        let modes = front.angular.as_ref().unwrap();
        assert_eq!(modes.cached_count(), if budget == 0 { 1 } else { 16 });
        let mask = Mask {
            preset: Preset::PhaseContrast,
            ..Default::default()
        }
        .fixed(front.spectrum.grid(), None, &cancel)
        .unwrap();
        relay.finish(&front, mask, 1., &cancel).unwrap()
    };
    let a = compute(0);
    let b = compute(64 * 1024 * 1024);
    assert_eq!(a.detected, b.detected);
    assert_eq!(
        a.rms_spectrum.unwrap().samples(),
        b.rms_spectrum.unwrap().samples()
    );
    assert!(a.out.power() > 0.01 && a.out.power() < object(64).power());
}

#[test]
fn incoherent_floor_mixes_powers_in_the_pupil_and_at_the_detector() {
    let cancel = false.into();
    let relay = Relay::default();
    let front = relay.prepare(object(64), &cancel).unwrap();
    let mask = Mask::default()
        .fixed(front.spectrum.grid(), None, &cancel)
        .unwrap();
    for share in [0., 0.25, 0.75] {
        let frame = relay.finish(&front, mask.clone(), share, &cancel).unwrap();
        let mean = front.object.power() / mask.grid().span_mm().powi(2);
        let rms = frame.rms_spectrum.unwrap();
        for (z, a) in rms.samples().iter().zip(front.spectrum.samples()) {
            let expected = share * a.norm_sqr() + (1. - share) * mean;
            assert!((z.norm_sqr() - expected).abs() < 1e-10);
        }
        assert!((rms.power() - front.object.power()).abs() < 1e-10);
        assert!((frame.out.power() - front.object.power()).abs() < 1e-10);
    }
}

#[test]
fn unequal_decentered_finite_pupils_reproduce_the_analytic_gaussian_image_and_phase_ramp() {
    let g = Grid::new(512, 0.01, 550.).unwrap();
    let mut relay = Relay {
        model: Model::Fresnel,
        ..Default::default()
    };
    let (f1, f2) = (50., 75.);
    let (a, b) = ([0.03, 0.045], [-0.06, -0.03]);
    for (lens, (f, center)) in relay.lenses.iter_mut().zip([(f1, a), (f2, b)]) {
        lens.focal_mm = f;
        lens.radius_mm = 1.15;
        lens.center_mm = center;
    }
    let sample = |x: f64, y: f64| {
        C::from((-((x - 0.085).powi(2) + (y + 0.077).powi(2)) / 0.118_f64.powi(2)).exp())
    };
    let object = Field::generate(g, sample);
    let frame = run(relay, object.clone(), &Mask::default(), 1.);
    assert!(frame.warnings.is_empty(), "{:?}", frame.warnings);
    let scale = f1 / f2;
    let exact = Field::generate(g, |x, y| {
        let (u, v) = (x - b[0], y - b[1]);
        let path = 2. * (f1 + f2) + (u * (b[0] - a[0]) + v * (b[1] - a[1])) / f2;
        -scale * sample(a[0] - scale * u, a[1] - scale * v) * phasor(path / g.wavelength_mm())
    });
    let energy = object.power();
    let difference: f64 = exact
        .samples()
        .iter()
        .zip(frame.out.samples())
        .map(|(a, b)| (a - b).norm_sqr())
        .sum();
    let relative = (difference * g.pitch_mm().powi(2) / energy).sqrt();
    assert!(relative < 2e-8, "field residual {relative:e}");
    assert!((frame.out.power() / energy - 1.).abs() < 1e-10);
}

#[test]
fn phase_sampling_uses_the_clear_intersection_and_detects_aberrated_lenses() {
    let g = Grid::new(64, 0.01, 550.).unwrap();
    let mut lens = Lens {
        radius_mm: 20.,
        focal_mm: 100.,
        ..Default::default()
    };
    let field = || Field::generate(g, |_, _| C::from(1.));
    // The physical rim is far outside this grid. The sampled part is smooth.
    assert!(!lens.apply(&mut field()).unwrap());
    lens.radius_mm = 0.2;
    lens.aberration.0[3] = 4.;
    assert!(lens.apply(&mut field()).unwrap());
    let mut relay = Relay {
        model: Model::Fresnel,
        ..Default::default()
    };
    relay.lenses[0] = lens;
    let front = relay.prepare(field(), &false.into()).unwrap();
    assert!(front.warnings.iter().any(|s| s.contains("Lens phase")));
}

#[test]
fn patch_finds_distinct_lattice_peaks_and_a_one_sided_phase_carrier() {
    let g = Grid::new(256, 1. / 128., 550.).unwrap();
    let patch = Region {
        center_mm: [0.03, 0.14],
        size_mm: [1.23, 0.72],
    };
    let a = Field::generate(g, |x, y| {
        let wave = |p: f64, q: f64| TAU * (x * p + y * q);
        C::from(4. + wave(9.21, 12.33).cos() + 0.7 * wave(18.42, 24.66).sin())
            + C::from_polar(0.29, wave(-26., 7.))
    });
    let peaks = patch.peaks(&a);
    assert_eq!(peaks.len(), 3, "{peaks:?}");
    for (p, [fx, fy]) in peaks
        .iter()
        .zip([[9.21, 12.33], [18.42, 24.66], [26., -7.]])
    {
        let [a, b] = p.frequency;
        assert!((fx - a).hypot(fy - b) < 0.012, "{peaks:?}");
    }
}

#[test]
fn thin_window_resolves_along_its_long_axis_and_flat_frames_are_empty() {
    let g = Grid::new(128, 1. / 128., 500.).unwrap();
    let patch = Region {
        center_mm: [0.; 2],
        size_mm: [0.9, 0.07],
    };
    let field = Field::generate(g, |x, _| C::from(1. + (TAU * 6. * x).cos()));
    let peaks = patch.peaks(&field);
    assert_eq!(peaks.len(), 1, "{peaks:?}");
    assert!((peaks[0].frequency[0] - 6.).abs() < 0.01);
    let flat = Field::generate(g, |_, _| C::new(0.41, 0.717));
    assert_eq!(patch.peaks(&flat), vec![]);
    assert!(
        Region {
            center_mm: [2., 0.],
            ..patch
        }
        .peaks(&field)
        .is_empty()
    );
}

#[test]
fn tilted_grating_stops_are_centered_on_the_illumination_spot() {
    let g = Grid::new(128, 1. / 128., 500.).unwrap();
    let mut a = Field::generate(g, |x, _| C::from(1. + 0.5 * (TAU * 7. * x).cos()));
    crate::illumination::Mode {
        direction: [0.0015, 0.002],
        weight: 1.,
    }
    .illuminate(&mut a);
    let mut mask = Mask::default();
    mask.select_peak([0.50, 0.2], 0.07, true);
    mask.pair_origin_mm = [0.15, 0.2];
    let frame = run(Relay::default(), a.clone(), &mask, 1.);
    assert!(frame.detected.iter().all(|i| (i - 1.).abs() < 1e-12));
    mask.preset = Preset::Isolate;
    let isolated = run(Relay::default(), a, &mask, 1.);
    for (i, &value) in isolated.detected.iter().enumerate() {
        let [x, _] = g.xy(i);
        assert!((value - (0.5 * (TAU * 7. * x).cos()).powi(2)).abs() < 1e-12);
    }
}
