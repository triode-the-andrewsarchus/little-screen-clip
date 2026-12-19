use super::super::{
    Bench, Kind, Part,
    plate::{Quality, expose},
    sampling::Input,
};
use super::{
    align,
    input::{self, Request},
    solve::{self, Options, View},
};
use egui::ecolor::gamma_u8_from_linear_f32;
use image::{Rgb, Rgb32FImage};
use std::sync::atomic::AtomicBool;

fn map(values: [[f32; 3]; 4]) -> solve::Map {
    let frames = values.map(|v| Rgb32FImage::from_pixel(5, 48, Rgb(v)));
    solve::reconstruct(
        frames.each_ref(),
        Options {
            linear: true,
            ..Options::default()
        },
        &false.into(),
    )
    .unwrap()
}
#[test]
fn measured_light_reproduces_four_exposures_through_the_bench() {
    let values = [
        [0.35, 0.1, 0.2],
        [0.25, 0.2, 0.1],
        [0.05, 0.3, 0.2],
        [0.15, 0.2, 0.3],
    ];
    let field = map(values);
    let mut scene = Bench::default().project.scene;
    let source = field.image(View::Total, 0.);
    scene.push(Part::new(Kind::Polarizer, 110.));
    scene[3].half = 80.;
    let input = Input {
        photo: &source,
        map: Some(&field),
        depth: None,
        cache: None,
    };
    for (i, expected) in values.into_iter().enumerate() {
        scene[3].light.axis = 45. * i as f64;
        let plate = expose(
            &scene,
            None,
            input,
            Quality::Full,
            &false.into(),
            &Default::default(),
        )
        .unwrap();
        for (actual, expected) in plate.pixels[(2, 24)].0.into_iter().zip(expected) {
            assert!(actual.abs_diff(gamma_u8_from_linear_f32(expected)) <= 1);
        }
    }
    let mut half = Part::new(Kind::Retarder, 96.);
    half.light.delay = 275.;
    scene.push(half);
    scene[3].light.axis = 0.;
    let output = expose(
        &scene,
        Some(550.),
        input,
        Quality::Full,
        &false.into(),
        &Default::default(),
    )
    .unwrap();
    assert!(output.pixels[(2, 24)][0].abs_diff(gamma_u8_from_linear_f32(values[2][0])) <= 1);
}

#[test]
fn diagonal_axis_and_inconsistent_pixels() {
    let diagonal = map([[0.25; 3], [0.5; 3], [0.25; 3], [0.; 3]]);
    assert_eq!(diagonal.pixels[0].strength_angle(), (1., 45.));
    let bad = map([[0.1; 3], [0.8; 3], [0.2; 3], [0.7; 3]]);
    assert_eq!(bad.pixels[0].confidence, 0.);
    assert_eq!(bad.pixels[0].q, [0.; 3]);
}
#[test]
fn aligns_translated_images_and_crops_overlap() {
    let frame = |offset: u32| {
        Rgb32FImage::from_fn(120, 90, |x, y| {
            Rgb(
                [(((x + 120 - offset) % 120 * 43 + y * 31 + ((x + 120 - offset) % 120) * y) % 251)
                    as f32
                    / 300.; 3],
            )
        })
    };
    let a = frame(0);
    let b = frame(2);
    let map = solve::reconstruct([&a, &b, &a, &b], Options::default(), &false.into()).unwrap();
    assert_eq!(map.registration.as_ref().unwrap().poses[1].offset, [2., 0.]);
    assert_eq!(map.size, [118, 90]);
}
#[test]
fn opposing_pair_calibration_recovers_known_exposure_differences() {
    let expected = [0.8, 1., 1.25, 0.95];
    let rows: Vec<_> = (0..40)
        .map(|k| {
            let (s, c) = (k as f32).sin_cos();
            let value = [
                0.3 + 0.17 * s,
                0.3 + 0.17 * c,
                0.3 - 0.17 * s,
                0.3 - 0.17 * c,
            ];
            std::array::from_fn(|i| [value[i] / expected[i]; 3])
        })
        .collect();
    for (actual, want) in align::gains(&rows).into_iter().zip(expected) {
        assert!((actual - want).abs() < 0.005);
    }
}
#[test]
fn bundled_capture_recovers_real_reflections() {
    let batch = input::run(
        &Default::default(),
        Default::default(),
        Options::default(),
        Request::Demo,
        &AtomicBool::new(false),
        &Default::default(),
    )
    .unwrap()
    .unwrap();
    let map = batch.result.unwrap().map;
    assert!(
        map.registration
            .as_ref()
            .unwrap()
            .poses
            .iter()
            .all(|t| t.offset == [0.; 2])
    );
    let bright = map
        .pixels
        .iter()
        .filter(|p| p.strength_angle().0 > 0.3 && p.confidence > 0.8)
        .count();
    assert!(bright > 10000, "{bright} strongly polarized pixels");
    // Real sensors are noisy and clipped highlights cannot be reconstructed.
    // Compare every channel over the reliable region in linear light.
    for (k, shot) in batch.shots.iter().enumerate() {
        let mut error = 0.;
        let mut count = 0;
        for (p, rgb) in map
            .pixels
            .iter()
            .zip(shot.as_ref().unwrap().light(true).pixels())
        {
            if p.confidence > 0.8 {
                let recovered = p.analyze(k as f32 * 45.);
                for (expected, actual) in rgb.0.into_iter().zip(recovered) {
                    error += (expected - actual).abs();
                    count += 1;
                }
            }
        }
        let mae = error / count as f32;
        assert!(mae < 0.01, "angle {}° mean error {mae}", k * 45);
    }
}

#[test]
fn recovers_subpixel_displacement_and_rotation_of_a_smooth_scene() {
    let at = |x: f64, y: f64| {
        let a = (x * 0.265 + y * 0.024).sin() + (0.219 * y - 0.126 * x).cos();
        let b = (0.0017 * x * y).cos() + (0.0021 * x * x + 0.001 * y * y).sin();
        Rgb([(0.5 + 0.11 * (a + b)) as f32; 3])
    };
    let (w, h) = (264, 196);
    let [dx, dy] = [1.375, -0.628];
    let angle = 0.68_f64;
    let (s, c) = angle.to_radians().sin_cos();
    let (cx, cy) = ((w - 1) as f64 / 2., (h - 1) as f64 / 2.);
    let a = Rgb32FImage::from_fn(w, h, |x, y| at(x as f64, y as f64));
    let b = Rgb32FImage::from_fn(w, h, |x, y| {
        let (x, y) = (x as f64 - dx - cx, y as f64 - dy - cy);
        at(cx + c * x + s * y, cy - s * x + c * y)
    });
    let fit = align::register(&[&a, &b], true, &false.into())[1];
    assert!(
        (fit.offset[0] - dx).abs() < 0.1 && (fit.offset[1] - dy).abs() < 0.1,
        "{fit:?}"
    );
    assert!((fit.angle - angle).abs() < 0.08, "{fit:?}");
}

fn raster_bytes(image: image::DynamicImage, format: image::ImageFormat) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, format).unwrap();
    bytes.into_inner()
}

#[test]
fn linearizes_before_averaging_and_keeps_sub_byte_precision_in_tiff() {
    let image = image::ImageBuffer::from_fn(1920, 8, |x, _| {
        Rgb([if x.is_multiple_of(2) { 0 } else { 65535u16 }, 16384, 16385])
    });
    let bytes = raster_bytes(
        image::DynamicImage::ImageRgb16(image),
        image::ImageFormat::Tiff,
    );
    let shot = input::decode(
        &Default::default(),
        "step.tiff".into(),
        &bytes,
        false,
        &false.into(),
    )
    .unwrap();
    assert_eq!(shot.size, [1920, 8]);
    assert_eq!(shot.light(false).dimensions(), (960, 4));
    let rgb = shot.light(false)[(0, 0)];
    assert!((rgb[0] - 0.5).abs() < 1e-6, "{rgb:?}");
    assert!(rgb[2] > rgb[1] && rgb[2] < 0.06);
    for linear in [false, true] {
        let preview = shot.frame(linear, false).sample([22.3, 2.]);
        assert_eq!(preview.peak[0], 1.);
        assert_eq!(preview.value[0], 0.5);
        let left = shot.frame(linear, true).sample([0., 2.]);
        assert_eq!(left.peak[0], 0.);
    }
    let native = shot.frame(true, true).sample([1., 2.]);
    assert_eq!(native.value, [1., 16384. / 65535., 16385. / 65535.]);
}

#[test]
fn linear_full_stokes_capture_fits_native_float_exr_and_preserves_origin() {
    use clip_optics::archive::Origin;
    let ctx = egui::Context::default();
    let cancel = false.into();
    let mut options = Options {
        count: 6,
        full_stokes: true,
        white: 4.,
        align: false,
        ..Default::default()
    };
    options.analyzer[2].black = [0.0005, 0.004, 0.015];
    options.analyzer[3].leakage = 0.03;
    options.analyzer[4].delay = [84., 90., 101.];
    options.analyzer[5].transmission = 0.83;
    let state = |x: u32, k: usize| {
        let i = if x.is_multiple_of(2) { 2.4 } else { 0.71 };
        [i, -0.12, 0.25, [-0.1, 0.4, 0.05][k]]
    };
    let shots = options
        .instrument()
        .iter()
        .map(|plate| {
            let image = Rgb32FImage::from_fn(1920, 8, |x, _| {
                Rgb(std::array::from_fn(|c| {
                    plate.predict(c, state(x, c)) as f32
                }))
            });
            let bytes = raster_bytes(
                image::DynamicImage::ImageRgb32F(image),
                image::ImageFormat::OpenExr,
            );
            Some(input::decode(&ctx, "calibration.exr".into(), &bytes, false, &cancel).unwrap())
        })
        .collect();
    let batch = input::run(
        &ctx,
        shots,
        options,
        Request::Original,
        &cancel,
        &Default::default(),
    )
    .unwrap()
    .unwrap();
    let result = batch.result.unwrap();
    assert_eq!(result.preview.size, [960, 4]);
    assert_eq!(result.map.size, [1920, 8]);
    assert_eq!(result.map.origin, Origin::MeasuredFull);
    assert_eq!(result.map.redundancy, 2);
    assert!((result.preview.pixels[0].i[0] - 1.555).abs() < 1e-5);
    for x in 0..2 {
        let p = result.map.pixels[x];
        for k in 0..3 {
            for (v, w) in p.state(Some(k)).into_iter().zip(state(x as u32, k)) {
                assert!((v - w).abs() < 2e-6, "{v} vs {w}");
            }
            assert!(result.map.quality[x].residual[k] < 1e-6);
        }
    }
    let bytes = result.map.encode().unwrap();
    let mut decoded = solve::Map::decode(&bytes).unwrap();
    assert_eq!(decoded.origin, Origin::MeasuredFull);
    assert!(decoded.quality.is_empty());
    for (p, q) in result.map.pixels.iter().zip(&decoded.pixels) {
        for c in 0..3 {
            assert_eq!(p.state(Some(c)), q.state(Some(c)));
        }
    }
    decoded.origin = Origin::MeasuredLinear;
    assert!(solve::Map::decode(&decoded.encode().unwrap()).is_err());
    assert!(
        input::run(
            &ctx,
            batch.shots,
            options,
            Request::Original,
            &true.into(),
            &Default::default()
        )
        .is_err()
    );
}

#[test]
fn fit_separates_sensor_flags_from_redundant_measurement_agreement() {
    let m = map([[1., 0., 0.32]; 4]);
    let d = m.quality[0];
    assert_eq!((d.clipped, d.dark), (1, 2));
    assert_eq!(d.confidence, [0, 0, 255]);
    assert_eq!(d.consistency, [255; 3]);
    let suspect = map([[0.5; 3], [0.04; 3], [0.5; 3], [0.04; 3]]);
    assert_eq!(suspect.quality[0].clipped, 0);
    assert_eq!(suspect.quality[0].consistency, [0; 3]);
    assert!(suspect.quality[0].residual[1] > 0.2);
}

#[test]
fn rotated_crop_maps_every_corner_inside_all_native_frames() {
    let poses = [
        align::Pose::default(),
        align::Pose {
            offset: [-1.4, 2.1],
            angle: -2.25,
            scale: 1.06,
        },
    ];
    let maps = poses.map(|p| p.transform([800, 600]));
    let ([x, y], [w, h]) = align::overlap([800, 600], &maps).unwrap();
    assert!(w > 690 && h > 500);
    for t in maps {
        for a in [x, x + w - 1] {
            for b in [y, y + h - 1] {
                let [i, j] = t.at(a as f64, b as f64);
                assert!((0.0..=799.).contains(&i) && (0.0..=599.).contains(&j));
            }
        }
    }
}

#[test]
fn captured_circular_component_passes_through_both_geometric_engines() {
    use super::super::{branch::Mode, imaging};
    use clip_optics::archive::Origin;
    let mut project = Bench::default().project;
    let mut wave = Part::new(Kind::Retarder, 96.);
    wave.light.delay = 137.5;
    wave.light.axis = 45.;
    wave.half = 80.;
    let mut analyzer = Part::new(Kind::Polarizer, 110.);
    analyzer.half = 80.;
    project.scene.extend([wave, analyzer]);
    let field = solve::Map::new(
        [17, 17],
        vec![
            solve::Pixel {
                i: [0.8; 3],
                v: [0.8, -0.8, 0.],
                ..Default::default()
            };
            17 * 17
        ],
        Origin::MeasuredFull,
    );
    let source = field.image(View::Total, 0.);
    let cancel = false.into();
    let section = expose(
        &project.scene,
        Some(550.),
        Input {
            photo: &source,
            map: Some(&field),
            depth: None,
            cache: None,
        },
        Quality::Full,
        &cancel,
        &Default::default(),
    )
    .unwrap();
    let check = |rgb: image::Rgba<u8>| {
        assert!(rgb[0] > 200 && rgb[1] < 4, "{rgb:?}");
        let ratio = egui::ecolor::linear_f32_from_gamma_u8(rgb[2])
            / egui::ecolor::linear_f32_from_gamma_u8(rgb[0]);
        assert!((ratio - 0.5).abs() < 0.025, "{rgb:?}");
    };
    check(section.pixels[(8, 8)]);
    for mode in [Mode::Direct, Mode::Enumerate, Mode::Sample] {
        project.scene[0].limits.image = mode;
        let full = imaging::expose(
            &project.scene,
            &project.imaging,
            imaging::Input {
                cache: None,
                photo: &source,
                map: Some(&field),
                depth: None,
            },
            Some(550.),
            Quality::Live,
            &cancel,
            &Default::default(),
        )
        .unwrap();
        check(full.pixels[(8, 8)]);
    }
}

#[test]
fn selecting_a_capture_pixel_shows_measured_readings_and_virtual_analyzer() {
    use crate::tools::art::ToolExport;
    use egui::{pos2, vec2};
    use egui_kittest::{Harness, kittest::Queryable};
    let mut h = Harness::builder()
        .with_size(vec2(1180., 830.))
        .build_ui_state(
            |ui, (bench, save): &mut (Bench, ToolExport)| {
                let c = &mut bench.capture;
                if c.result.is_none() {
                    c.options.linear = true;
                    c.options.align = false;
                    let shots = [90, 80, 40, 50].map(|v| {
                        let frame = image::RgbImage::from_pixel(40, 40, Rgb([v; 3]));
                        let buf = raster_bytes(
                            image::DynamicImage::ImageRgb8(frame),
                            image::ImageFormat::Png,
                        );
                        Some(
                            input::decode(ui.ctx(), "light.png".into(), &buf, false, &false.into())
                                .unwrap(),
                        )
                    });
                    let batch = input::run(
                        ui.ctx(),
                        shots.into(),
                        c.options,
                        Request::Process,
                        &false.into(),
                        &Default::default(),
                    )
                    .unwrap()
                    .unwrap();
                    c.shots = batch.shots;
                    c.result = batch.result;
                }
                bench.capture_editor(ui, 800., false, save);
            },
            (Bench::default(), ToolExport::default()),
        );
    h.run_steps(2);
    h.get_by_role_and_label(egui::Role::Button, "90°").click();
    h.run_steps(2);
    assert_eq!(h.state().0.capture.angle, 90.);
    let at = pos2(745., 480.);
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.step();
    h.drop_at(at);
    h.run_steps(4);
    assert!(h.state().0.capture.sample.is_some());
    h.get_by_label("Residual");
    assert_eq!(h.get_all_by_label("0.35294").count(), 2);
    assert_eq!(h.get_all_by_label("0.15686").count(), 2);
    h.get_by_label("Circular");
    h.get_by_label("Fit uncertainty · 1σ").click();
    h.run_steps(3);
    h.get_by_label("Linear fit assumes V = 0. Circular uncertainty is unavailable.");
}

#[test]
fn interpolating_a_clipped_channel_preserves_its_warning_and_other_colors() {
    let mut images = [
        [0.4, 0.5, 0.4],
        [0.4, 0.4, 0.45],
        [0.4, 0.3, 0.4],
        [0.4, 0.4, 0.35],
    ]
    .map(|rgb| Rgb32FImage::from_pixel(24, 16, Rgb(rgb)));
    images[0][(8, 5)][0] = 1.;
    images[0][(8, 6)][1] = 1.;
    let mut options = Options {
        linear: true,
        align: false,
        ..Default::default()
    };
    options.manual[0].offset = [0.25, 0.];
    let m = solve::reconstruct(images.each_ref(), options, &false.into()).unwrap();
    let w = m.size[0] as usize;
    let affected = &m.quality[5 * w + 7];
    assert_eq!(affected.clipped, 1);
    assert_eq!(affected.confidence, [0, 255, 255]);
    assert_eq!(m.quality[5 * w + 8].clipped, 1);
    assert_eq!(m.quality[5 * w + 9].clipped, 0);
    assert_eq!(m.quality[6 * w + 7].clipped, 2);
    let p = m.pixels[5 * w + 7];
    assert_eq!(p.q[0], 0.);
    assert!((p.q[1] - 0.2).abs() < 1e-6 && (p.u[2] - 0.1).abs() < 1e-6);
}

#[test]
fn the_motion_probe_uses_preview_footprints_but_reports_original_pixel_units() {
    use super::raster::{Frame, Preview};
    use clip_optics::polarimetry::motion::Finding;
    let source = |k: u32| Preview {
        mean: Rgb32FImage::from_fn(88, 64, |i, j| {
            let (mut x, mut y) = (f64::from(i), f64::from(j));
            if k % 2 == 1 && x > 40. {
                x -= 0.6;
                y += 0.4;
            }
            let t = 0.35 + 0.11 * (x * 0.5).sin() + 0.09 * (y * 0.6).cos();
            Rgb([t as f32; 3])
        }),
        peak: None,
    };
    let frames = [0, 1, 2, 3].map(source);
    let o = Options {
        align: false,
        linear: true,
        ..Default::default()
    };
    let mut reg =
        solve::Registration::new(&frames.each_ref(), [264, 192], &o, &false.into()).unwrap();
    let map = solve::solve(
        &frames.each_ref().map(Frame::Preview),
        reg.clone(),
        &o,
        &false.into(),
        &Default::default(),
    )
    .unwrap();
    assert!(View::Motion.available(Some(&map)));
    let image = map.image(View::Motion, 0.);
    assert_eq!(image[(62, 32)][0], 255);
    assert_eq!(image[(20, 32)][0], image[(20, 32)][2]);
    let (a, b, shift) = reg.motion_at([62, 32]).unwrap();
    assert_eq!((a, b), ([0, 2].as_slice(), [1, 3].as_slice()));
    let Finding::Shift { pixels: [x, y], .. } = shift else {
        panic!("missing motion")
    };
    assert!((x - 1.8).abs() < 0.16 && (y + 1.2).abs() < 0.16, "{x},{y}");
    reg.set_grid([264, 192]).unwrap();
    assert_eq!(reg.motion_at([187, 97]).unwrap().2, shift);
    assert!(!View::Motion.available(None));
}

#[test]
fn bracket_refits_only_the_qualified_channel_and_keeps_sensor_warnings() {
    let frames = [
        [1., 1., 0.6],
        [0.8, 1., 0.5],
        [0.3, 0.3, 0.2],
        [0.6, 0.6, 0.3],
    ]
    .map(|v| Rgb32FImage::from_pixel(5, 48, Rgb(v)));
    let options = Options {
        linear: true,
        align: false,
        recover_clipped: true,
        protect: false,
        ..Options::default()
    };
    let m = solve::reconstruct(frames.each_ref(), options, &false.into()).unwrap();
    let q = m.quality[0];
    assert_eq!(std::mem::size_of::<solve::Quality>(), 24);
    assert_eq!((q.clipped, q.recovered, q.exact), (3, 1, 1));
    assert!(q.confidence[0] > 200 && q.confidence[2] > 200);
    assert_eq!(q.confidence[1], 0);
    for (actual, expected) in m.pixels[0]
        .state(Some(0))
        .into_iter()
        .zip([1.4, 0.8, 0.2, 0.])
    {
        assert!((actual - expected).abs() < 1e-6);
    }
    assert!(View::Recovery.available(Some(&m)));
    assert_eq!(m.image(View::Recovery, 0.)[(0, 0)].0, [255, 0, 0, 255]);
    assert_eq!(m.image(View::Consistency, 0.)[(0, 0)][0], 128);
    assert_eq!(m.image(View::Problems, 0.)[(0, 0)][0], 255);
    assert!(!View::Recovery.available(Some(&map([[0.1; 3]; 4]))));
}
