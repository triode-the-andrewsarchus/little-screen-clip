use super::{
    super::{Project, V, light::Stokes, plate::Quality, presets},
    Input, expose,
    train::{Train, pupil_sample},
};
use clip_optics::depth::{Map as DepthMap, Units};
use image::{Rgba, RgbaImage};
use std::sync::atomic::AtomicBool;

#[test]
fn sequential_analysis_requires_one_photo() {
    let mut p = Project::default();
    p.scene.push(p.scene[0].clone());
    assert_eq!(Train::build(&p.scene, &p.imaging).err().unwrap().0, Some(3));
    p.scene[3].muted = true;
    assert!(Train::build(&p.scene, &p.imaging).is_ok());
}

// A black photograph isolates the auxiliary light, which should agree pixel for pixel.
fn compare_plates(
    p: &Project,
    photo: &RgbaImage,
    quality: Quality,
    size: (u32, u32),
    rows: usize,
) -> (RgbaImage, (&'static str, usize, usize)) {
    let progress = Default::default();
    let section = super::super::plate::expose(
        &p.scene,
        None,
        photo.into(),
        quality,
        &false.into(),
        &progress,
    )
    .unwrap();
    assert_eq!(section.pixels.dimensions(), size);
    assert!((0.0..=1.).contains(&section.fraction));
    assert_eq!(progress.read(), ("Rows", rows, rows));
    let full = expose(
        &p.scene,
        &p.imaging,
        photo.into(),
        None,
        quality,
        &false.into(),
        &progress,
    )
    .unwrap();
    assert_eq!(full.pixels, section.pixels);
    (full.pixels, progress.read())
}

#[test]
fn ember_lamp_is_smooth_and_matches_in_both_modes() {
    let index = presets::GROUPS[presets::IMAGE_FX]
        .1
        .iter()
        .position(|&s| s == "Ember leak")
        .unwrap();
    let p = presets::make(presets::IMAGE_FX, index);
    let dark = RgbaImage::from_pixel(2, 480, Rgba([0, 0, 0, 255]));
    let (pixels, stage) = compare_plates(&p, &dark, Quality::Full, (2, 480), 960);
    assert_eq!(stage, ("Lamp rows", 480, 480));
    let red: Vec<_> = pixels
        .rows()
        .map(|mut row| i32::from(row.next().unwrap()[0]))
        .collect();
    assert!(red.iter().max().unwrap() > &120);
    let stripes = red
        .windows(3)
        .filter(|w| (w[0] + w[2] - 2 * w[1]).abs() > 4)
        .count();
    assert!(stripes < red.len() / 20, "{stripes} abrupt row changes");
}

#[test]
fn portrait_plate_can_render_at_source_size_or_limit_in_both_modes() {
    let p = Project::default();
    let photo = RgbaImage::new(100, 1000);
    for (quality, size) in [
        (Quality::Full, (100, 1000)),
        (Quality::Limit(640), (64, 640)),
    ] {
        let (_, (stage, done, total)) = compare_plates(&p, &photo, quality, size, size.1 as usize);
        assert_eq!(stage, "Pupil samples");
        assert!(total > 0 && done == total);
    }
}

#[test]
fn skew_rays_meet_at_twice_the_focal_length() {
    let p = Project::default();
    let t = Train::build(&p.scene, &p.imaging).unwrap();
    let obj = V::new(10., -8.);
    for i in 0..32 {
        let ray = t.launch(obj, pupil_sample(i, 32), 0.).unwrap();
        let hit = t
            .trace(ray, 550., Stokes::emit(t.source, 0., 550.))
            .unwrap();
        assert!((hit.point + obj).norm() < 1e-9);
    }
}

#[test]
fn shaped_pupil_rotates_and_limits_area() {
    let mut p = Project::default();
    let count = |p: &Project| {
        let t = Train::build(&p.scene, &p.imaging).unwrap();
        let mut extent = V::zeros();
        let mut n = 0;
        for i in 0..2000 {
            let ray = t.launch(V::zeros(), pupil_sample(i, 2000), 0.).unwrap();
            if let Some(hit) = t.trace(ray, 550., Stokes::emit(t.source, 0., 550.)) {
                extent = extent.sup(&hit.slope.abs());
                n += 1;
            }
        }
        (extent, n)
    };
    p.imaging.blades = 4;
    p.imaging.squeeze = 0.5;
    let (a, n) = count(&p);
    assert!((610..665).contains(&n) && a.x > 1.9 * a.y);
    p.imaging.rotation = 90.;
    let (b, _) = count(&p);
    assert!(b.y > 1.9 * b.x);
}

#[test]
fn plate_inverts_only_vertical_axis_and_depth_defocuses_point() {
    let p = Project::default();
    let mut photo = RgbaImage::new(81, 81);
    photo.put_pixel(32, 29, Rgba([255; 4]));
    let cancel = AtomicBool::new(false);
    let render = |depth| {
        expose(
            &p.scene,
            &p.imaging,
            Input {
                cache: None,
                photo: &photo,
                map: None,
                depth,
            },
            None,
            Quality::Full,
            &cancel,
            &Default::default(),
        )
    };
    let sharp = render(None).unwrap().pixels;
    assert!(sharp[(32, 51)][0] > 220);
    let depth = DepthMap::new(
        [81, 81],
        Units::Relative,
        (0..81 * 81)
            .map(|i| [if i < 150 { 2. } else { 1. }, 0.8])
            .collect(),
    )
    .unwrap();
    let blurred = render(Some(&depth)).unwrap().pixels;
    assert!(blurred[(32, 51)][0] < 100);
    assert!(blurred.pixels().filter(|v| v[0] > 10).count() > 8);
    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(render(None).is_none());
}

#[test]
fn assemblies_pass_axial_rays_in_three_dimensions() {
    for i in 0..presets::GROUPS[5].1.len() {
        let p = presets::make(5, i);
        let t = Train::build(&p.scene, &p.imaging).unwrap();
        let hit = t
            .trace(
                t.launch(V::zeros(), V::zeros(), 0.).unwrap(),
                546.,
                Stokes::emit(t.source, 0., 546.),
            )
            .unwrap();
        assert!(hit.point.norm() < 1e-6 && hit.light.i > 0.);
    }
}

#[test]
fn image_quality_recovers_known_focus_and_contrast() {
    let mut p = Project::default();
    p.scene[2].pos.x += 4.;
    let t = Train::build(&p.scene, &p.imaging).unwrap();
    let a = super::spots::Spot::trace(&t, V::zeros(), None, 512).unwrap();
    assert!((a.fit.focus() + 4.).abs() < 1e-7);
    assert!(a.fit.rms(-4.) < 1e-6);
    assert!((a.contrast(0.).x - 1.).abs() < 1e-8);
    assert!(a.contrast(1.).x < 0.25);
    assert!(a.contrast(10000.).norm() < 1e-9);
    let ideal = Project::default();
    let b =
        super::spots::measure(&ideal, V::new(0., 21.), 8, 256, &AtomicBool::new(false)).unwrap();
    let edge = b.last().unwrap().as_ref().unwrap();
    assert!(edge.distortion.abs() < 1e-6);
    assert!(edge.throughput < b[0].as_ref().unwrap().throughput);
}

#[test]
fn glass_slab_ghost_has_two_reflections_and_two_transmissions() {
    use super::super::{Kind, Part};
    let mut p = Project::default();
    p.scene[1] = Part::new(Kind::Slab, 160.);
    let t = Train::build(&p.scene, &p.imaging).unwrap();
    let n = p.scene[1].ior(546.);
    let r = ((n - 1.) / (n + 1.)).powi(2);
    let ray = t.launch(V::zeros(), V::zeros(), 0.).unwrap();
    let mut sequence = vec![];
    let hit = t
        .follow(
            ray,
            546.,
            Stokes::emit(t.source, 0., 546.),
            Some([0, 1]),
            |pt| sequence.push(pt.x),
        )
        .unwrap();
    assert_eq!(sequence, vec![20., 153., 167., 153., 167., 300.]);
    assert!((hit.light.i - r * r * (1. - r).powi(2)).abs() < 1e-10);
}
#[test]
fn spectrum_preserves_neutrals_and_warm_lamp_favors_red() {
    let mut s = super::spectral::Spectrum::default();
    for bands in [3, 9, 31, 81] {
        s.bands = bands;
        for c in 0..3 {
            for budget in [4, 8, 12, 48, 81] {
                let samples = s.samples(c, None, budget);
                assert_eq!(samples.len(), budget);
                let mean = samples.iter().map(|s| s.1).sum::<f64>() / samples.len() as f64;
                assert!((mean - 1.).abs() < 1e-9);
            }
        }
    }
    s.kelvin = 2856.;
    let total = |c| s.samples(c, None, 81).iter().map(|s| s.1).sum::<f64>();
    assert!(total(0) > total(1) && total(1) > total(2));
}
#[test]
fn real_analyzer_leaks_and_material_retards() {
    use super::super::{Kind, Part};
    let mut p = Part::new(Kind::Polarizer, 0.);
    let mut light = Stokes::emit(&Part::new(Kind::Source, 0.), 0., 550.);
    light.filter(&p, 0., 550.);
    p.light.axis = 90.;
    p.light.leakage = 0.01;
    let mut crossed = light;
    crossed.filter(&p, 0., 550.);
    assert!((crossed.i - 0.005).abs() < 1e-8);
    let mut film = Part::new(Kind::Retarder, 1.);
    film.light.thickness_um = 27.5;
    film.light.birefringence = 0.01;
    light.filter(&film, 0., 550.);
    light.filter(&p, 0., 550.);
    assert!((light.i - 0.5).abs() < 1e-8);
}

fn live_camera(p: &Project, photo: &RgbaImage) -> super::super::plate::Exposure {
    expose(
        &p.scene,
        &p.imaging,
        photo.into(),
        None,
        Quality::Live,
        &AtomicBool::new(false),
        &Default::default(),
    )
    .unwrap()
}

#[test]
fn complete_camera_project_roundtrips_and_rejects_invalid_settings() {
    let mut p = presets::make(5, 4);
    p.imaging.active = true;
    p.imaging.camera.active = true;
    p.imaging.spectrum.bands = 9;
    p.imaging.stray.active = true;
    p.scene[0].light.curve.0[2] = 0.25;
    let json = serde_json::to_vec(&p).unwrap();
    let loaded = Project::decode(&json).unwrap();
    assert_eq!(loaded.imaging, p.imaging);
    assert_eq!(loaded.scene[0].light.curve.0[2], 0.25);
    let photo = RgbaImage::from_pixel(40, 32, Rgba([120, 105, 130, 255]));
    let out = live_camera(&loaded, &photo);
    assert!(out.pixels.pixels().any(|p| p[0] > 20));
    for (section, key, value) in [
        ("spectrum", "bands", 82),
        ("camera", "pitch", 0),
        ("stray", "boost", 9999),
    ] {
        let mut invalid = serde_json::to_value(&p).unwrap();
        invalid["imaging"][section][key] = value.into();
        assert!(Project::decode(&serde_json::to_vec(&invalid).unwrap()).is_err());
    }
}

#[test]
fn full_field_renders_auxiliary_beam_bleed_alongside_photo() {
    let mut p = presets::make(0, 9);
    p.imaging.active = true;
    let photo = RgbaImage::from_pixel(32, 24, Rgba([15, 15, 15, 255]));
    let out = live_camera(&p, &photo);
    let max_blue = out.pixels.pixels().map(|px| px[2]).max().unwrap();
    let max_red = out.pixels.pixels().map(|px| px[0]).max().unwrap();
    assert!(max_blue > 80 && max_red > 50);
}

#[test]
fn full_field_renders_graduated_nd_gel_filter() {
    let mut p = presets::make(1, 10);
    p.imaging.active = true;
    let photo = RgbaImage::from_pixel(24, 24, Rgba([180, 180, 180, 255]));
    let out = live_camera(&p, &photo);
    let top = out.pixels[(12, 2)].0;
    let bot = out.pixels[(12, 21)].0;
    assert_ne!(top, bot);
}

#[test]
fn full_field_renders_multi_slit_gobo_pattern() {
    use super::super::{Kind, Part};
    let mut p = Project::default();
    let mut gobo = Part::new(Kind::SlitMask, 290.);
    gobo.half = 25.;
    gobo.slit_count = 3;
    gobo.slit_duty = 0.35;
    p.scene.push(gobo);
    p.imaging.active = true;
    let photo = RgbaImage::from_pixel(24, 30, Rgba([200, 200, 200, 255]));
    let out = live_camera(&p, &photo);
    let bright = out.pixels.pixels().filter(|px| px[0] > 40).count();
    let dark = out.pixels.pixels().filter(|px| px[0] < 10).count();
    assert!(
        bright > 0 && dark > 0,
        "expected gobo stripes: bright={bright}, dark={dark}"
    );
}

#[test]
fn every_image_layout_exposes_a_full_field_plate() {
    let photo = RgbaImage::from_pixel(32, 24, Rgba([120, 115, 110, 255]));
    for (g, (_, names)) in presets::GROUPS.iter().enumerate() {
        for (i, name) in names.iter().enumerate() {
            let p = presets::make(g, i);
            if !p.photo() {
                continue;
            }
            assert!(p.check_image().is_ok(), "{name}");
            let out = live_camera(&p, &photo);
            assert!((0.0..=1.).contains(&out.fraction), "{name}");
            assert_eq!(out.pixels.dimensions(), photo.dimensions(), "{name}");
            if *name == "Three-strip print" {
                for c in 0..3 {
                    let sum: usize = out.pixels.pixels().map(|v| v[c] as usize).sum();
                    assert!(sum > 20 * 32 * 24, "missing projector {c}");
                }
            }
        }
    }
}

#[test]
fn second_projector_adds_light_until_bypassed() {
    let mut p = Project::default();
    let photo = RgbaImage::from_pixel(32, 24, Rgba([90, 90, 90, 255]));
    let center = |p: &Project| live_camera(p, &photo).pixels[(16, 12)][0];
    let single = center(&p);
    p.scene.push(p.scene[0].clone());
    assert!(center(&p) > single + 20);
    p.scene[3].muted = true;
    assert_eq!(center(&p), single);
}

#[test]
fn folded_arm_and_direct_arm_reach_separate_plate_locations() {
    use super::super::{Kind::*, Part};
    let mut p = Project::default();
    p.scene[0].pos = V::zeros();
    p.scene[1] = Part::new(Splitter, 30.);
    p.scene[1].light.split = 0.4;
    p.scene.push(Part::new(Flat, 30.));
    p.scene[3].pos.y = -10.;
    for i in [1, 3] {
        p.scene[i].half = 4.;
        p.scene[i].angle = 45.;
    }
    for (kind, flux) in [(Splitter, [0.6, 0.4]), (CopyBeam, [1., 1.])] {
        p.scene[1].kind = kind;
        let t = Train::open(&p.scene, &p.scene[0], &p.scene[2], &p.imaging);
        let ray = t.emit(V::new(4., 0.), V::zeros(), 0.).unwrap();
        let mut hits = Vec::new();
        t.arrivals(ray, 550., Stokes::emit(t.source, 0., 550.), |a| {
            hits.push(a)
        });
        assert_eq!(hits.len(), 2);
        assert_ne!(hits[0].route, hits[1].route);
        for (i, a) in hits.iter().enumerate() {
            assert!((a.hit.point - V::new(4., -10. * i as f64)).norm() < 1e-7);
            assert!((a.hit.light.i - flux[i]).abs() < 1e-7);
        }
    }
}

#[test]
fn positive_negative_and_stacked_slides_modulate_both_axes() {
    let photo = RgbaImage::from_fn(32, 24, |x, y| Rgba([(32 + 3 * x + 4 * y) as u8, 0, 0, 255]));
    let slide = |i| live_camera(&presets::make(3, i), &photo).pixels;
    let (pos, neg, stack) = (slide(0), slide(1), slide(2));
    for (x, y) in [(6, 4), (22, 4), (6, 18), (22, 18)] {
        let value = pos[(x, y)][0];
        assert!(
            value.abs_diff(photo[(31 - x, y)][0]) <= 1,
            "{x} {y} got {value}"
        );
        assert!(neg[(x, y)][0].abs_diff(255 - value) <= 1);
        assert!(stack[(x, y)][0] < value);
    }
}

#[test]
fn crystal_images_have_distinct_routes_and_the_analyzer_extinguishes_each() {
    use super::super::Kind;
    let mut p = presets::make(2, 16);
    let analyzer = p
        .scene
        .iter()
        .position(|p| p.kind == Kind::Polarizer)
        .unwrap();
    let collect = |p: &Project| {
        let t = Train::open(&p.scene, &p.scene[0], &p.scene[2], &p.imaging);
        let ray = t.emit(V::zeros(), V::zeros(), 0.).unwrap();
        let mut hits = Vec::new();
        t.arrivals(ray, p.nm, Stokes::emit(t.source, 0., p.nm), |a| {
            hits.push(a)
        });
        hits.sort_by(|a, b| a.hit.point.y.total_cmp(&b.hit.point.y));
        hits
    };
    let both = collect(&p);
    assert_eq!(both.len(), 2);
    assert_ne!(both[0].route, both[1].route);
    assert!((both[0].hit.point.y + 3.52).abs() < 0.03);
    assert!(both[1].hit.point.norm() < 1e-10);
    for (k, axis) in [90., 0.].into_iter().enumerate() {
        p.scene[analyzer].light.axis = axis;
        let one = collect(&p);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].route, both[k].route);
        assert!((one[0].hit.light.i - 2. * both[k].hit.light.i).abs() < 1e-10);
    }
    assert!(Train::build(&p.scene, &p.imaging).is_err());
}

#[test]
fn analyzer_moves_the_photographed_stripe_by_the_predicted_calcite_walkoff() {
    let mut p = presets::make(2, 16);
    let photo = RgbaImage::from_fn(48, 96, |_, y| {
        let a = if (46..50).contains(&y) { 180 } else { 0 };
        Rgba([a, a, a, 255])
    });
    let positions = [0., 90.].map(|axis| {
        p.scene[3].light.axis = axis;
        let frame = live_camera(&p, &photo).pixels;
        let mut y_sum = 0.;
        let mut power = 0.;
        for (_, y, c) in frame.enumerate_pixels() {
            let w = c[1] as f64;
            power += w;
            y_sum += y as f64 * w;
        }
        assert!(power > 0.);
        y_sum / power * 2. * p.scene[2].half / frame.height() as f64
    });
    assert!(
        ((positions[0] - positions[1]).abs() - 3.52).abs() < 0.25,
        "{positions:?}"
    );
}

#[test]
fn subpixel_black_and_white_stripes_deliver_half_power_through_both_cameras_and_slides() {
    use super::super::plate::{self, Progress};
    let image = RgbaImage::from_fn(64, 48, |x, _| {
        let value = if x % 2 == 0 { 0 } else { 255 };
        Rgba([value, value, value, 255])
    });
    let quality = Quality::Limit(32);
    for mut p in [Project::default(), presets::make(3, 0), presets::make(3, 1)] {
        let cancel = false.into();
        let progress = Progress::default();
        let expose_center = |p: &Project, image: &RgbaImage| {
            let input = Input::from(image);
            let section =
                plate::expose(&p.scene, None, input, quality, &cancel, &progress).unwrap();
            let full = expose(
                &p.scene, &p.imaging, input, None, quality, &cancel, &progress,
            )
            .unwrap();
            [section, full].map(|frame| {
                assert_eq!(frame.pixels.dimensions(), (32, 24));
                frame.pixels[(16, 12)][0]
            })
        };
        let stripes = expose_center(&p, &image);
        // Compare to independent half-power illumination, including finite
        // pupil throughput and any field-dependent loss in each camera.
        let value = if p.scene[1].negative { 0 } else { 255 };
        let open = RgbaImage::from_pixel(64, 48, Rgba([value, value, value, 255]));
        p.scene[0].light.power *= 0.5;
        let expected = expose_center(&p, &open);
        for (measured, reference) in stripes.into_iter().zip(expected) {
            assert!(
                reference > 175 && measured.abs_diff(reference) <= 1,
                "{stripes:?} vs {expected:?}"
            );
        }
    }
}

#[test]
fn skew_detector_history_retains_both_ports_in_the_incidence_frame() {
    use super::super::{Kind, Part, branch::Mode, detector};
    let mut p = Project::default();
    let nm = 558.;
    p.scene[1] = Part::new(Kind::Slab, 160.);
    p.scene[1].light.tint = [190; 3];
    p.scene[0].limits.image = Mode::Enumerate;
    p.scene[0].light.degree = 0.84;
    p.scene[0].light.ellipticity = 14.;
    let t = Train::build(&p.scene, &p.imaging).unwrap();
    let ray = t.launch(V::zeros(), V::new(0.33, -0.22), 0.).unwrap();
    let light = Stokes::emit(t.source, 0., nm);
    let mut legs = vec![];
    let direct = t
        .travel::<true>(ray, nm, light, None, |leg| legs.push(leg))
        .unwrap();
    assert_eq!(legs.len(), 3);
    for step in &legs[..2] {
        let surface = step.interface.as_ref().unwrap();
        assert!(surface.s.z.abs() < 0.9);
        let inc = surface.incident;
        let r = surface.event.reflected;
        let t = surface.event.transmitted.unwrap();
        assert!((r.light.i + t.light.i - inc.light.i).abs() < 1e-12);
        assert!(inc.direction.dot(&surface.s).abs() < 1e-12);
        for (port, c) in [
            (r, surface.event.coefficients.r),
            (t, surface.event.coefficients.t),
        ] {
            assert!((port.direction.cross(&surface.s).norm() - 1.).abs() < 1e-12);
            let mut expected = inc.light;
            expected.apply(c);
            assert!((expected.q - port.light.q).abs() < 1e-12);
            assert!((expected.u - port.light.u).abs() < 1e-12);
            assert!((expected.v - port.light.v).abs() < 1e-12);
        }
    }
    let exit = legs[1].interface.as_ref().unwrap();
    let absorption = p.scene[1]
        .transmission(nm)
        .powf((legs[1].end - legs[1].start).norm() / 10.);
    assert!((exit.incident.light.i - legs[1].light.i * absorption).abs() < 1e-12);
    assert!((exit.event.transmitted.unwrap().light.i - direct.light.i).abs() < 1e-12);

    p.scene.push(Part::new(Kind::Slide, 60.));
    let t = Train::open(&p.scene, &p.scene[0], &p.scene[2], &p.imaging);
    let mut routes = Vec::new();
    t.arrivals(ray, nm, light, |a| routes.push(a.route));
    assert!(routes.len() > 1);
    let mut replay = t.replay(ray, nm, light, routes[0]).unwrap();
    assert_eq!(replay.legs.len(), 4);
    detector::apply_slides(&mut replay.legs, &p.scene, [0.25].into_iter());
    let after = replay.legs[2].interface.as_ref().unwrap();
    assert!((after.incident.light.i - 0.25 * exit.incident.light.i).abs() < 1e-12);
    assert!((after.event.reflected.light.v - 0.25 * exit.event.reflected.light.v).abs() < 1e-12);
    assert!((after.event.transmitted.unwrap().light.i - 0.25 * direct.light.i).abs() < 1e-12);
    let ghost = t.replay(ray, nm, light, routes[1]).unwrap();
    let itinerary: Vec<_> = ghost
        .legs
        .windows(2)
        .filter_map(|pair| {
            let event = pair[0].interface.as_ref()?;
            Some((
                event.face.unwrap(),
                event.recorded_reflection(&pair[1]).unwrap(),
            ))
        })
        .collect();
    assert_eq!(itinerary, [(0, false), (1, true), (0, true), (1, false)]);
}

#[test]
fn both_geometric_plates_retain_an_hdr_exposure_even_where_the_preview_is_white() {
    use super::super::capture::solve::{Map, Pixel};
    use clip_optics::archive::Origin;
    let p = Project::default();
    let picture = RgbaImage::from_pixel(7, 6, Rgba([255; 4]));
    let cancel = false.into();
    let progress = Default::default();
    for full in [false, true] {
        let measure = |value| {
            let pixel = Pixel {
                i: [value; 3],
                ..Pixel::default()
            };
            let map = Map::new([7, 6], vec![pixel; 42], Origin::Generated);
            let input = Input {
                photo: &picture,
                cache: None,
                depth: None,
                map: Some(&map),
            };
            if full {
                expose(
                    &p.scene,
                    &p.imaging,
                    input,
                    Some(550.),
                    Quality::Live,
                    &cancel,
                    &progress,
                )
            } else {
                super::super::plate::expose(
                    &p.scene,
                    Some(550.),
                    input,
                    Quality::Live,
                    &cancel,
                    &progress,
                )
            }
            .unwrap()
        };
        let base = measure(1.);
        let hdr = measure(16.);
        let mut bright = 0;
        for (k, (one, sixteen)) in base.linear.pixels().zip(hdr.linear.pixels()).enumerate() {
            assert_eq!(one.0.map(|v| v * 16.), sixteen.0);
            if sixteen[0] > 1. {
                assert_eq!(hdr.pixels[(k as u32 % 7, k as u32 / 7)][0], 255);
                bright += 1;
            }
        }
        assert!(bright > 0);
    }
}

fn combing_score(img: &image::Rgb32FImage) -> (usize, usize) {
    let (w, h) = img.dimensions();
    let mut comb_h = 0usize;
    let mut comb_v = 0usize;
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let c = img[(x, y)][1];
            let l = img[(x - 1, y)][1];
            let r = img[(x + 1, y)][1];
            let u = img[(x, y - 1)][1];
            let d = img[(x, y + 1)][1];
            if (l - c) * (r - c) > 0. && (0.5 * (l + r) - c).abs() > 0.025 {
                comb_h += 1;
            }
            if (u - c) * (d - c) > 0. && (0.5 * (u + d) - c).abs() > 0.025 {
                comb_v += 1;
            }
        }
    }
    (comb_h, comb_v)
}

#[test]
fn three_x_magnified_full_field_gradient_has_no_combing() {
    use super::super::{Kind, Part, plate::Budget};
    let mut p = Project::default();
    p.imaging.active = true;
    p.imaging.rays = 8;
    // 3x magnification relay: source at 0, f=75 lens at 100, plate at 400.
    p.scene[0].pos.x = 0.;
    p.scene[0].half = 10.;
    p.scene[1] = Part::new(Kind::Thin, 100.);
    p.scene[1].focal = 75.;
    p.scene[1].half = 40.;
    p.scene[2].pos.x = 400.;
    p.scene[2].half = 30.;
    let gradient = RgbaImage::from_fn(192, 128, |x, y| {
        let r = (x * 255 / 191) as u8;
        let g = (y * 255 / 127) as u8;
        Rgba([r, g, ((r as u16 + g as u16) / 2) as u8, 255])
    });
    let out = expose(
        &p.scene,
        &p.imaging,
        (&gradient).into(),
        Some(550.),
        Quality::Render(192, Budget::HIGH),
        &AtomicBool::new(false),
        &Default::default(),
    )
    .unwrap();
    let (comb_h, comb_v) = combing_score(&out.linear);
    assert!(
        comb_h < 25 && comb_v < 45,
        "expected minimal 1px combing at 3x mag (baseline was 66646 / 8114), got comb_h={comb_h}, comb_v={comb_v}"
    );
}

#[test]
fn fresnel_lens_full_field_avoids_cross_zone_seams() {
    use super::super::{Kind, Part, plate::Budget};
    let mut p = Project::default();
    p.imaging.active = true;
    p.imaging.rays = 48;
    p.scene[1] = Part::new(Kind::Fresnel, 160.);
    p.scene[1].focal = 70.;
    p.scene[1].fresnel_zones = 6;
    p.scene[1].half = 30.;
    let gradient = RgbaImage::from_fn(128, 96, |x, y| {
        let r = (60 + x * 160 / 127) as u8;
        let g = (60 + y * 160 / 95) as u8;
        Rgba([r, g, 140, 255])
    });
    let out = expose(
        &p.scene,
        &p.imaging,
        (&gradient).into(),
        Some(550.),
        Quality::Render(128, Budget::HIGH),
        &AtomicBool::new(false),
        &Default::default(),
    )
    .unwrap();
    let (comb_h, comb_v) = combing_score(&out.linear);
    assert!(
        comb_v < 200 && comb_h < 700,
        "expected Fresnel mesh to suppress coarse cross-zone seams (baseline comb_v=8505), got comb_h={comb_h}, comb_v={comb_v}"
    );
}

#[test]
fn vignetted_circular_stop_does_not_collapse_to_top_left_corner() {
    use super::super::{Kind, Part, plate::Budget};
    let mut p = Project::default();
    p.imaging.active = true;
    p.imaging.rays = 8;
    let mut stop = Part::new(Kind::Stop, 155.);
    stop.half = 4.5;
    p.scene.insert(1, stop);
    let white = RgbaImage::from_pixel(64, 64, Rgba([200; 4]));
    let out = expose(
        &p.scene,
        &p.imaging,
        (&white).into(),
        Some(550.),
        Quality::Render(64, Budget::HIGH),
        &AtomicBool::new(false),
        &Default::default(),
    )
    .unwrap();
    let corner = out.linear[(0, 0)][1];
    assert!(
        corner < 0.05,
        "vignetted corner at (0,0) should stay dark instead of collecting collapsed cells, got {corner}"
    );
}

#[test]
fn qmc_defocused_full_field_eliminates_low_ray_spiral_lattice_and_batches_sum_exactly() {
    use super::super::{
        detector::{Parameter, Request},
        plate::{BatchSpec, Budget},
    };
    let mut p = Project::default();
    p.imaging.active = true;
    p.imaging.rays = 48;
    p.scene[2].pos.x -= 28.;
    let gradient = RgbaImage::from_fn(128, 96, |x, y| {
        let r = (40 + x * 180 / 127) as u8;
        let g = (40 + y * 180 / 95) as u8;
        Rgba([r, g, 128, 255])
    });
    let quality = Quality::Render(128, Budget::HIGH);
    let out = expose(
        &p.scene,
        &p.imaging,
        (&gradient).into(),
        Some(550.),
        quality,
        &AtomicBool::new(false),
        &Default::default(),
    )
    .unwrap();
    let (comb_h, comb_v) = combing_score(&out.linear);
    assert!(
        comb_h < 20 && comb_v < 20,
        "expected QMC defocused gradient to avoid Moire lattice (baseline 1161/1697), got comb_h={comb_h}, comb_v={comb_v}"
    );

    p.imaging.rays = 96;
    let cancel = AtomicBool::new(false);
    let progress = Default::default();
    let req = Request {
        scene: &p.scene,
        input: (&gradient).into(),
        single: Some(550.),
        quality,
        cancel: &cancel,
        progress: &progress,
        query: Parameter::I,
    };
    let full_batch = super::render::expose_batch(req, &p.imaging, BatchSpec::Full, false).unwrap();
    let full = full_batch.combined_linear();
    let base = full_batch.base_target;
    let half = base / 2;
    let b0 = super::render::expose_batch(
        req,
        &p.imaging,
        BatchSpec::Slice {
            offset: 0,
            count: half,
        },
        false,
    )
    .unwrap();
    let b1 = super::render::expose_batch(
        req,
        &p.imaging,
        BatchSpec::Slice {
            offset: half,
            count: base - half,
        },
        false,
    )
    .unwrap();
    let total = (b0.count_even + b0.count_odd + b1.count_even + b1.count_odd) as f32;
    let ce0 = b0.count_even as f32;
    let co0 = b0.count_odd as f32;
    let ce1 = b1.count_even as f32;
    let co1 = b1.count_odd as f32;
    let mut max_err = 0f32;
    for y in 0..96u32 {
        for x in 0..128u32 {
            for c in 0..3 {
                let sum = (b0.mean_even[(x, y)][c] * ce0
                    + b0.mean_odd[(x, y)][c] * co0
                    + b1.mean_even[(x, y)][c] * ce1
                    + b1.mean_odd[(x, y)][c] * co1)
                    / total;
                max_err = max_err.max((sum - full[(x, y)][c]).abs());
            }
        }
    }
    assert!(max_err < 1e-5, "batch sum differed by {max_err}");
}

#[test]
fn variance_guided_denoiser_smooths_diffuser_noise_and_keeps_focused_sharp_plate_exact() {
    use super::super::{
        Kind, Part,
        detector::{Parameter, Request},
        plate::{BatchSpec, Budget},
    };
    let cancel = AtomicBool::new(false);
    let progress = Default::default();
    let photo = RgbaImage::from_fn(48, 36, |x, y| {
        let v = if x < 24 && y < 18 { 220 } else { 40 };
        Rgba([v, v, v, 255])
    });
    // 1) Sharp focused 1:1 setup: wide cone so the 29 mm lens pupil is unvignetted,
    // plus a stopped-down pinhole pass whose half-buffer variance stays <= 1e-8.
    let mut sharp_p = Project::default();
    sharp_p.imaging.active = true;
    sharp_p.imaging.rays = 16;
    sharp_p.scene[0].half_angle = 60.;
    let sharp_batch = super::render::expose_batch(
        Request {
            scene: &sharp_p.scene,
            input: (&photo).into(),
            single: Some(550.),
            quality: Quality::Render(48, Budget::HIGH),
            cancel: &cancel,
            progress: &progress,
            query: Parameter::I,
        },
        &sharp_p.imaging,
        BatchSpec::Full,
        false,
    )
    .unwrap();
    let sharp_lin = sharp_batch.combined_linear();
    let sharp_pixels: Vec<[f32; 3]> = sharp_lin.pixels().map(|p| p.0).collect();
    let sharp_var: Vec<f32> = sharp_batch
        .mean_even
        .pixels()
        .zip(sharp_batch.mean_odd.pixels())
        .map(|(e, o)| {
            (0..3)
                .map(|c| 0.25 * (e.0[c] - o.0[c]).powi(2))
                .fold(0f32, f32::max)
        })
        .collect();
    let sharp_denoised = clip_kernels::denoise::atrous_variance_guided(
        &sharp_pixels,
        &sharp_var,
        48,
        36,
        1.5,
        4,
        &cancel,
    )
    .unwrap();
    let max_sharp_diff = sharp_denoised
        .iter()
        .zip(&sharp_pixels)
        .flat_map(|(a, b)| (0..3).map(move |c| (a[c] - b[c]).abs()))
        .fold(0f32, f32::max);
    assert!(
        max_sharp_diff < 5e-3,
        "focused 1:1 edge should stay untouched, max_diff={max_sharp_diff}"
    );
    for ((a, b), &v) in sharp_denoised.iter().zip(&sharp_pixels).zip(&sharp_var) {
        if v <= 1e-8 {
            assert_eq!(a, b);
        }
        for c in 0..3 {
            let qa = egui::ecolor::gamma_u8_from_linear_f32(a[c]);
            let qb = egui::ecolor::gamma_u8_from_linear_f32(b[c]);
            assert!(
                qa.abs_diff(qb) <= 1,
                "unexpected quantized delta at sharp pixel: {qa} vs {qb}"
            );
        }
    }

    let mut pinhole_p = sharp_p;
    pinhole_p.scene[1].half = 2.0;
    let pinhole_batch = super::render::expose_batch(
        Request {
            scene: &pinhole_p.scene,
            input: (&photo).into(),
            single: Some(550.),
            quality: Quality::Render(48, Budget::HIGH),
            cancel: &cancel,
            progress: &progress,
            query: Parameter::I,
        },
        &pinhole_p.imaging,
        BatchSpec::Full,
        false,
    )
    .unwrap();
    let pinhole_lin = pinhole_batch.combined_linear();
    let pinhole_pixels: Vec<[f32; 3]> = pinhole_lin.pixels().map(|p| p.0).collect();
    let pinhole_var: Vec<f32> = pinhole_batch
        .mean_even
        .pixels()
        .zip(pinhole_batch.mean_odd.pixels())
        .map(|(e, o)| {
            (0..3)
                .map(|c| 0.25 * (e.0[c] - o.0[c]).powi(2))
                .fold(0f32, f32::max)
        })
        .collect();
    let pinhole_denoised = clip_kernels::denoise::atrous_variance_guided(
        &pinhole_pixels,
        &pinhole_var,
        48,
        36,
        1.5,
        4,
        &cancel,
    )
    .unwrap();
    assert_eq!(
        pinhole_denoised, pinhole_pixels,
        "stopped-down focused 1:1 plate should remain bit-exact"
    );

    // 2) Noisy diffuser plate vs high-sample reference.
    let mut diff_p = Project::default();
    diff_p.imaging.active = true;
    let mut diff = Part::new(Kind::Diffuser, 160.5);
    diff.diffuser_spread = 18.;
    diff.half = 40.;
    diff_p.scene.insert(2, diff);

    let run_rays = |rays| {
        let mut proj = diff_p.clone();
        proj.imaging.rays = rays;
        super::render::expose_batch(
            Request {
                scene: &proj.scene,
                input: (&photo).into(),
                single: Some(550.),
                quality: Quality::Render(48, Budget::HIGH),
                cancel: &cancel,
                progress: &progress,
                query: Parameter::I,
            },
            &proj.imaging,
            BatchSpec::Full,
            false,
        )
        .unwrap()
    };
    let ref_lin = run_rays(256).combined_linear();
    let low_batch = run_rays(16);
    let low_lin = low_batch.combined_linear();
    let low_pixels: Vec<[f32; 3]> = low_lin.pixels().map(|p| p.0).collect();
    let low_var: Vec<f32> = low_batch
        .mean_even
        .pixels()
        .zip(low_batch.mean_odd.pixels())
        .map(|(e, o)| {
            (0..3)
                .map(|c| 0.25 * (e.0[c] - o.0[c]).powi(2))
                .fold(0f32, f32::max)
        })
        .collect();
    let denoised = clip_kernels::denoise::atrous_variance_guided(
        &low_pixels,
        &low_var,
        48,
        36,
        1.5,
        4,
        &cancel,
    )
    .unwrap();
    let mse = |vals: &[[f32; 3]]| -> f32 {
        vals.iter()
            .zip(ref_lin.pixels())
            .map(|(a, b)| (a[1] - b.0[1]).powi(2))
            .sum::<f32>()
            / (48 * 36) as f32
    };
    let raw_mse = mse(&low_pixels);
    let den_mse = mse(&denoised);
    assert!(
        den_mse < raw_mse,
        "expected denoiser to lower diffuser MSE vs reference: raw={raw_mse} denoised={den_mse}"
    );
}

#[test]
#[ignore = "requires a hardware wgpu compute adapter"]
fn gpu_raster_matches_cpu_full_field_plate_and_replicas() {
    use super::super::{
        detector::{Parameter, Request},
        plate::{BatchSpec, Budget, Progress},
    };
    let mut project = if let Ok(layout) = std::env::var("LITTLE_CLIP_OPTICS_BENCH_LAYOUT") {
        let (g, i) = presets::GROUPS
            .iter()
            .enumerate()
            .find_map(|(group, (_, names))| {
                names
                    .iter()
                    .position(|&name| name == layout)
                    .map(|i| (group, i))
            })
            .expect("known optics photo layout");
        presets::make(g, i)
    } else {
        let mut p = Project::default();
        p.scene[2].pos.x -= 24.;
        p
    };
    project.imaging.active = true;
    project.imaging.rays = 16;
    let width = std::env::var("LITTLE_CLIP_OPTICS_BENCH_WIDTH")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(192)
        .clamp(32, 3840);
    let photo = RgbaImage::from_fn(width, width * 2 / 3, |x, y| {
        Rgba([(x * 13) as u8, (y * 11) as u8, ((x + y) * 3) as u8, 255])
    });
    let cancel = AtomicBool::new(false);

    for spec in [
        BatchSpec::Full,
        BatchSpec::Slice {
            offset: 3,
            count: 6,
        },
    ] {
        let render = |gpu_raster| {
            let progress = Progress::default();
            let request = Request {
                scene: &project.scene,
                input: (&photo).into(),
                single: Some(550.),
                quality: Quality::Render(width, Budget::HIGH),
                cancel: &cancel,
                progress: &progress,
                query: Parameter::I,
            };
            let start = std::time::Instant::now();
            let output = super::render::expose_batch(request, &project.imaging, spec, gpu_raster)
                .expect("valid optical plate");
            assert_eq!(
                progress.used_gpu_raster(),
                gpu_raster,
                "unexpected rasterizer"
            );
            eprintln!("{width}px {spec:?} GPU {gpu_raster}: {:?}", start.elapsed());
            output
        };
        let cpu = render(false);
        let gpu = render(true);
        assert!((cpu.fraction - gpu.fraction).abs() < 2e-4);
        assert_eq!(
            (cpu.count_even, cpu.count_odd),
            (gpu.count_even, gpu.count_odd)
        );
        for (a, b) in [(cpu.mean_even, gpu.mean_even), (cpu.mean_odd, gpu.mean_odd)] {
            let max_error = a
                .iter()
                .zip(b.iter())
                .fold(0.0_f32, |err, (a, b)| err.max((a - b).abs()));
            assert!(max_error < 0.001, "{spec:?} GPU raster error {max_error}");
        }
    }
}

#[test]
#[ignore = "requires a hardware wgpu compute adapter"]
fn gpu_raster_matches_all_photo_layouts_and_layered_depth() {
    use super::super::{
        detector::{Parameter, Request},
        plate::{BatchSpec, Budget, Progress},
    };
    let photo = RgbaImage::from_fn(56, 40, |x, y| {
        Rgba([(x * 7) as u8, (y * 9) as u8, ((x + y) * 3) as u8, 255])
    });
    let depth = DepthMap::new(
        [56, 40],
        Units::Relative,
        (0..56 * 40)
            .map(|i| {
                [
                    1. + ((11 * (i % 56) + 5 * (i / 56)) % 256) as f32 / 256.,
                    0.8,
                ]
            })
            .collect(),
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    let compare = |project: &Project, name: &str, depth: Option<&DepthMap>| {
        let mut settings = project.imaging;
        settings.active = true;
        settings.rays = 6;
        let render = |gpu| {
            let progress = Progress::default();
            let out = super::render::expose_batch(
                Request {
                    scene: &project.scene,
                    input: Input {
                        depth,
                        ..(&photo).into()
                    },
                    single: Some(550.),
                    quality: Quality::Render(56, Budget::HIGH),
                    cancel: &cancel,
                    progress: &progress,
                    query: Parameter::I,
                },
                &settings,
                BatchSpec::Full,
                gpu,
            )
            .unwrap_or_else(|| panic!("Failed to render {name}"));
            assert_eq!(progress.used_gpu_raster(), gpu, "{name}");
            assert_eq!(progress.used_cpu_raster(), !gpu, "{name}");
            out
        };
        let cpu = render(false);
        let gpu = render(true);
        assert!(
            (cpu.fraction - gpu.fraction).abs() < 0.001,
            "{name} coverage {:?} vs {:?}",
            cpu.fraction,
            gpu.fraction
        );
        for (a, b) in [(cpu.mean_even, gpu.mean_even), (cpu.mean_odd, gpu.mean_odd)] {
            let peak = a.iter().fold(1.0_f32, |peak, v| peak.max(v.abs()));
            let error = a
                .iter()
                .zip(b.iter())
                .fold(0.0_f32, |err, (a, b)| err.max((a - b).abs()));
            assert!(
                error < 0.002 * peak,
                "{name} pixel error {error}, peak {peak}"
            );
        }
    };
    let mut count = 0;
    for (group, (_, names)) in presets::GROUPS.iter().enumerate() {
        for (i, name) in names.iter().enumerate() {
            let project = presets::make(group, i);
            if project.photo() {
                compare(&project, name, None);
                count += 1;
            }
        }
    }
    compare(&Project::default(), "sequential depth", Some(&depth));
    compare(
        &presets::make(2, 16),
        "calcite with layered depth",
        Some(&depth),
    );
    eprintln!(
        "CPU/GPU plate and coverage parity across {count} photo layouts and two depth fixtures"
    );
}

#[test]
#[ignore = "requires a hardware wgpu compute adapter"]
fn gpu_raster_samples_resident_directional_stokes_views() {
    use super::super::{
        capture::solve::{Map, Pixel},
        detector::{Parameter, Request},
        plate::{BatchSpec, Budget, Progress},
        sampling::Cache,
    };
    use clip_optics::{
        archive::Origin,
        lightfield::{Array, Frame, Plane, Stack},
    };
    use std::sync::Arc;

    let size = [48, 36];
    let cancel = AtomicBool::new(false);
    let mut project = Project::default();
    project.scene[2].pos.x -= 18.;
    project.imaging.rays = 8;
    let mut cache = Cache::new(Arc::new(RgbaImage::from_pixel(
        size[0],
        size[1],
        Rgba([255; 4]),
    )));
    // One case includes a singleton axis. The other exercises stride offsets
    // into a rectangular view array and clipping at its angular edges.
    for count in [[1, 3], [3, 2]] {
        let array = Array {
            count,
            step: [0.25, 0.21],
            plane: Plane::Slopes,
            ..Default::default()
        };
        let frames = (0..array.views())
            .map(|view| {
                Arc::new(
                    Frame::stokes(size, Origin::Generated, None, &cancel, |i| {
                        let intensity = 0.3 + 0.08 * view as f32 + 0.02 * (i % 9) as f32;
                        [
                            [intensity; 3],
                            [-0.11, 0.04, -0.06],
                            [0.052; 3],
                            [-0.025; 3],
                        ]
                    })
                    .unwrap(),
                )
            })
            .collect();
        cache.angular = Some(Arc::new(Stack::new(array, 0.1, frames).unwrap()));
        let map = Map::new(
            size,
            vec![Pixel::default(); (size[0] * size[1]) as usize],
            Origin::Generated,
        );
        let render = |gpu| {
            let progress = Progress::default();
            let out = super::render::expose_batch(
                Request {
                    scene: &project.scene,
                    input: cache.input(Some(&map), None),
                    single: Some(550.),
                    quality: Quality::Render(size[0], Budget::HIGH),
                    cancel: &cancel,
                    progress: &progress,
                    query: Parameter::Q,
                },
                &project.imaging,
                BatchSpec::Slice {
                    offset: 3,
                    count: 8,
                },
                gpu,
            )
            .unwrap();
            assert_eq!(progress.used_gpu_raster(), gpu);
            assert_eq!(progress.used_cpu_raster(), !gpu);
            out.combined_linear()
        };
        let cpu = render(false);
        let gpu = render(true);
        assert!(cpu.iter().any(|p| p.abs() > 0.001));
        let error = cpu
            .iter()
            .zip(gpu.iter())
            .fold(0.0_f32, |err, (a, b)| err.max((a - b).abs()));
        assert!(error < 0.0002, "{count:?} directional sample error {error}");
    }
}
