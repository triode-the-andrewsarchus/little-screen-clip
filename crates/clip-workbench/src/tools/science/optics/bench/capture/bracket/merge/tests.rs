use super::super::super::super::{
    Project,
    detector::{Parameter, Request},
    imaging,
    plate::{BatchSpec, Quality},
    sampling,
};
use super::super::super::{Native, Shot, original::Original};
use super::*;
use image::Luma;

fn frame(w: u32, h: u32, time: f32, at: impl Fn(u32, u32) -> f32) -> BracketFrame {
    BracketFrame {
        camera_rgb: Rgb32FImage::from_fn(w, h, |x, y| Rgb([(at(x, y) * time).min(1.); 3])),
        saturated: GrayImage::from_fn(w, h, |x, y| {
            Luma([if at(x, y) * time >= 1. { 255 } else { 0 }])
        }),
        to_rgb: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
    }
}

#[test]
fn radiance_ratios_survive_recovery_and_full_field_projection() {
    check_projection(false);
}

#[test]
#[ignore = "requires a hardware wgpu compute adapter"]
fn radiance_ratios_survive_the_gpu_full_field_rasterizer() {
    check_projection(true);
}

fn check_projection(gpu: bool) {
    let scene = |_: u32, y: u32| if y < 16 { 0.4 } else { 1.6 };
    let raws = [frame(24, 32, 0.25, scene), frame(24, 32, 1., scene)];
    let m = run(&raws, &[0.25, 1.], 1, false, &false.into()).unwrap();
    assert_eq!(m.flags[(12, 23)].0[0], RECOVERED);
    assert!((m.rgb[(12, 23)].0[0] / m.rgb[(12, 8)].0[0] - 4.).abs() < 1e-5);

    let ctx = egui::Context::default();
    let shot = Shot::from_project(
        &ctx,
        Native::Float(std::sync::Arc::new(m.rgb)),
        &false.into(),
    )
    .unwrap();
    let original = Original::prepare(&ctx, shot);
    let source = original.source();
    let mut cache = sampling::Cache::new(source.full.clone());
    cache.exposure = source.exposure.cloned();
    let p = Project::default();
    let progress = Default::default();
    let output = imaging::expose_batch(
        Request {
            scene: &p.scene,
            input: cache.input(None, None),
            single: None,
            quality: Quality::Full,
            cancel: &false.into(),
            progress: &progress,
            query: Parameter::I,
        },
        &p.imaging,
        BatchSpec::Full,
        gpu,
    )
    .unwrap()
    .combined_linear();
    assert_eq!(progress.used_gpu_raster(), gpu);
    let low = output[(12, 24)].0[1];
    let high = output[(12, 7)].0[1];
    assert!(high > 1., "{high}, {low}");
    assert!((high / low - 4.).abs() < 0.01, "{high}, {low}");
}

#[test]
fn motion_uses_reference_and_all_clipped_uses_shortest_measurement() {
    let raws = [
        frame(8, 8, 0.25, |x, _| if x == 0 { 8. } else { 0.9 }),
        frame(8, 8, 1., |x, _| if x == 0 { 8. } else { 0.2 }),
    ];
    let m = run(&raws, &[0.25, 1.], 1, false, &false.into()).unwrap();
    assert_eq!(m.flags[(1, 1)].0[0], MOTION);
    assert!((m.rgb[(1, 1)].0[0] - 0.2).abs() < 1e-6);
    assert_eq!(m.flags[(0, 1)].0[0], CLIPPED);
    assert_eq!(m.rgb[(0, 1)].0[0], 4.);
}

#[test]
fn aligns_translation_without_cropping_reference_or_smearing_edges() {
    let detail =
        |x: u32, y: u32| 0.09 + 0.29 * ((x as f32 * 0.124).sin() * (y as f32 * 0.14).cos()).abs();
    let raws = [
        frame(128, 96, 0.5, |x, y| {
            detail(x.saturating_add(3), y.saturating_sub(2))
        }),
        frame(128, 96, 1., detail),
    ];
    let m = run(&raws, &[0.5, 1.], 1, true, &false.into()).unwrap();
    let [x, y] = m.offsets[0];
    assert!((x + 3.).abs() <= 0.25 && (y - 2.).abs() <= 0.25, "{x}, {y}");
    assert_eq!(m.rgb.dimensions(), (128, 96));
    assert!((m.rgb[(0, 10)].0[0] - detail(0, 10)).abs() < 1e-6);
    assert!((m.rgb[(32, 40)].0[0] - detail(32, 40)).abs() < 0.003);
}

#[test]
#[ignore = "requires the external RAW files documented in docs/optical-wave-lab-user.md"]
fn actual_raw_brackets() {
    let root = std::path::PathBuf::from(std::env::var_os("LSC_TEST_RAW_BRACKETS").unwrap());
    for (names, align) in [
        (&["IMG_9814.CR3", "IMG_9815.CR3", "IMG_9816.CR3"][..], false),
        (
            &[
                "20201122_07.16.48_DSC_3542.nef",
                "20201122_07.16.48_DSC_3543.nef",
                "20201122_07.16.48_DSC_3544.nef",
                "20201122_07.16.48_DSC_3545.nef",
                "20201122_07.16.50_DSC_3546.nef",
            ][..],
            true,
        ),
    ] {
        let mut seconds = Vec::new();
        let mut frames = Vec::new();
        for name in names {
            let bytes = std::fs::read(root.join(name)).unwrap();
            seconds.push(
                little_clip_core::raw_image::bracket_info(&bytes)
                    .unwrap()
                    .seconds
                    .unwrap(),
            );
            frames.push(little_clip_core::raw_image::bracket_frame(&bytes, &false.into()).unwrap());
        }
        let m = run(&frames, &seconds, 0, align, &false.into()).unwrap();
        let total = m.flags.len();
        let rates = [RECOVERED, MOTION, CLIPPED, DARK]
            .map(|b| m.flags.iter().filter(|&&v| v & b != 0).count() as f64 * 100. / total as f64);
        eprintln!(
            "{} · shutter times {seconds:?} · offsets {:?} · recovered/motion/clipped/low signal % {rates:?}",
            names[0], m.offsets
        );
        let radiance_error = overlap_error(&frames, &seconds, &m.offsets);
        eprintln!("Median overlap error per frame, in EV · {radiance_error:?}");
        assert!(radiance_error.into_iter().all(|ev| ev.abs() < 0.15));
        let max = m.rgb.iter().copied().fold(0., f32::max);
        assert!(
            max > 2. && rates[0] > 0.01 && rates[0] < 10.,
            "{max} {rates:?}"
        );
        assert!(m.rgb.iter().all(|v| v.is_finite() && *v >= 0.));
        if align {
            assert!(m.offsets.iter().any(|s| s[0].hypot(s[1]) >= 10.));
            assert!(rates[1] > 0.01);
        } else {
            assert!(rates[2] > 0.001);
        }
    }
}

// Use a sparse grid to check radiometry independently of the fusion weights.
fn overlap_error(frames: &[BracketFrame], times: &[f64], offsets: &[[f64; 2]]) -> Vec<f32> {
    let base = Exposure {
        frame: &frames[0],
        gain: 1.,
        offset: [0.; 2],
    };
    let (w, h) = base.frame.camera_rgb.dimensions();
    frames
        .iter()
        .zip(times)
        .zip(offsets)
        .skip(1)
        .map(|((frame, &time), &offset)| {
            let target = Exposure {
                frame,
                gain: (time / times[0]) as f32,
                offset,
            };
            let mut ratios = Vec::new();
            for y in (0..h).step_by(64) {
                for x in (0..w).step_by(64) {
                    let a = base.at(f64::from(x), f64::from(y)).unwrap();
                    if let Some(b) = target.at(f64::from(x), f64::from(y))
                        && !a.clipped
                        && !b.clipped
                        && a.peak().min(b.peak()) > 0.025
                    {
                        ratios.push((b.peak() / (a.peak() * b.gain)).log2());
                    }
                }
            }
            ratios.sort_by(f32::total_cmp);
            ratios[ratios.len() / 2]
        })
        .collect()
}
