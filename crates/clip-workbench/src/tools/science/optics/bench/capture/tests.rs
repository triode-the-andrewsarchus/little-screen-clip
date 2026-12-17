use super::super::{
    Bench, Kind, Part,
    plate::{Quality, expose},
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
    for (i, expected) in values.into_iter().enumerate() {
        scene[3].light.axis = 45. * i as f64;
        let plate = expose(
            &scene,
            None,
            &source,
            Some(&field),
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
        &source,
        Some(&field),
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
    assert_eq!(map.shifts[1], [2, 0]);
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
    )
    .unwrap()
    .unwrap();
    let map = batch.result.unwrap().map;
    assert_eq!(map.shifts, [[0; 2]; 4]);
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
        for (p, rgb) in map.pixels.iter().zip(shot.as_ref().unwrap().rgb.pixels()) {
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
