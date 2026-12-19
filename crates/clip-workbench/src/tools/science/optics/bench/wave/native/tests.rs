use super::super::super::capture::solve::Pixel;
use super::*;
use clip_optics::archive::Origin;

fn scene(input: Input) -> (Project, Assets) {
    let mut project = Project::default();
    project.wave.input = input;
    project.wave.rgb = true;
    project.wave.normalize = false;
    let photo = image::RgbaImage::from_fn(35, 19, |x, y| {
        image::Rgba([x as u8 * 7, y as u8 * 12, 32, 255])
    });
    let assets = Assets {
        photo: Some((TextureId::Managed(7), Arc::new(photo))),
        ..Default::default()
    };
    (project, assets)
}

fn run(p: &Project, assets: &Assets, options: Options) -> Print {
    render::render(
        &egui::Context::default(),
        Plan::new(p, assets, options).unwrap(),
        &p.wave,
        p.nm,
        assets,
        &Progress::default(),
        &false.into(),
    )
    .unwrap()
}

#[test]
fn native_crop_keeps_source_color_and_exports_unclipped_float_tiff() {
    for input in [Input::Slide, Input::Emitter] {
        let (mut p, assets) = scene(input);
        let output = run(&p, &assets, Options::default());
        assert_eq!(output.rgb.dimensions(), (35, 19));
        assert_eq!(&output.after.pixels, &assets.photo.as_ref().unwrap().1);
        p.wave.relay.lenses[1].focal_mm = 50.;
        p.wave.exposure = 7.;
        let out = run(
            &p,
            &assets,
            Options {
                upright: false,
                padding: 1.5,
                ..Default::default()
            },
        );
        assert!(out.rgb[(0, 0)][0] > 3.);
        let tiff = tiff(&out.rgb).unwrap();
        let decoded = image::load_from_memory_with_format(&tiff, image::ImageFormat::Tiff).unwrap();
        assert_eq!(decoded.as_rgb32f().unwrap(), out.rgb.as_ref());
    }
}

#[test]
fn native_retarder_data_precedes_viewing_analyzer_and_retains_provenance() {
    let (mut p, mut a) = scene(Input::StokesEmitter);
    let map = LightMap::new(
        [21, 37],
        vec![
            Pixel {
                i: [1.; 3],
                u: [1.; 3],
                ..Default::default()
            };
            21 * 37
        ],
        Origin::MeasuredLinear,
    );
    a.map = Some((TextureId::Managed(42), Arc::new(map)));
    let s = &mut p.wave;
    s.rgb = false;
    p.nm = 540.;
    s.polarized.pupil.delay_nm = 135.;
    s.polarized.analyze = true;
    s.polarized.detector.ellipticity_deg = -45.;
    let output = run(&p, &a, Options::default());
    assert!(output.rgb[(9, 3)][0].abs() < 1e-6);
    let map = output.map.unwrap();
    assert_eq!(map.size, [21, 37]);
    assert_eq!(map.origin, Origin::Generated);
    assert_eq!(map.simulation.unwrap().source, Some(Origin::MeasuredLinear));
    assert!((map.pixels[0].v[0] - 1.).abs() < 1e-6);
    assert!((map.pitch_mm.unwrap() - p.wave.width_mm / 37.).abs() < 1e-12);
}

#[test]
fn applying_a_new_mask_invalidates_native_output_and_stops_pending_work() {
    let (mut p, assets) = scene(Input::Slide);
    let ctx = egui::Context::default();
    let mut session = Session::default();
    let plan = Plan::new(&p, &assets, session.options).unwrap();
    session.start(&ctx, &p, &assets, plan);
    let token = session.pending.as_ref().unwrap().token.clone();
    p.wave.mask.preset = Preset::Vortex;
    session.poll(&ctx, &p, &assets);
    assert!(token.load(Ordering::Relaxed));
    assert!(session.request.is_none() && session.result.is_none());
}

#[test]
fn direct_photographic_import_preserves_highlights_and_16_bit_calibration() {
    use super::super::super::capture::decode_exposure;
    use image::{Rgb, Rgb32FImage};
    let (mut p, mut assets) = scene(Input::Slide);
    let ctx = egui::Context::default();
    let cancel = false.into();
    let photo = Rgb32FImage::from_fn(53, 38, |x, y| {
        Rgb([1.25 + x as f32 * 0.1, y as f32 * 0.02, 0.5])
    });
    let bytes = tiff(&photo).unwrap();
    assets.exposure =
        Some(decode_exposure(&ctx, "detector.tiff".into(), &bytes, false, &cancel).unwrap());
    p.wave.precision = precision::Encoding::Srgb;
    let print = run(&p, &assets, Options::default());
    assert_eq!(print.rgb.dimensions(), (53, 38));
    for (x, y) in [(1, 2), (27, 0), (42, 36)] {
        assert!((print.rgb[(x, y)][0] - photo[(x, y)][0]).abs() < 1e-6);
    }
    let amplitude = source::object(&p.wave, &assets, p.nm, Some(0), &false.into()).unwrap();
    assert!(amplitude.samples().iter().any(|z| z.norm_sqr() > 5.));
    let photo = image::ImageBuffer::from_fn(45, 31, |x, _| Rgb([30000 + x as u16; 3]));
    let mut bytes = std::io::Cursor::new(vec![]);
    photo
        .write_to(&mut bytes, image::ImageFormat::Tiff)
        .unwrap();
    assets.exposure = Some(
        decode_exposure(&ctx, "linear16.tif".into(), bytes.get_ref(), false, &cancel).unwrap(),
    );
    let encoded = run(&p, &assets, Options::default());
    let key = assets.source_id(&p.wave);
    p.wave.precision = precision::Encoding::Linear;
    assert_ne!(key, assets.source_id(&p.wave));
    let linear = run(&p, &assets, Options::default());
    assert!(encoded.rgb[(0, 0)][0] < 0.2);
    assert!((linear.rgb[(0, 0)][0] - 30000. / 65535.).abs() < 1e-6);
    assert!((linear.rgb[(1, 0)][0] - linear.rgb[(0, 0)][0] - 1. / 65535.).abs() < 1e-7);
}

#[test]
fn original_exposure_matches_the_weighted_sum_of_oblique_illuminations() {
    use clip_optics::illumination::Profile;
    let (mut p, assets) = scene(Input::Slide);
    p.wave.illumination.radius = 2.;
    p.wave.illumination.profile = Profile::Pair;
    p.wave.mask.preset = Preset::Knife;
    let options = Options::default();
    assert_eq!(Plan::new(&p, &assets, options).unwrap().exposures, 2);
    let pair = run(&p, &assets, options);
    p.wave.illumination.profile = Profile::Point;
    let [a, b] = [-2., 2.].map(|angle| {
        p.wave.illumination.center[0] = angle;
        run(&p, &assets, options)
    });
    for ((&mix, &x), &y) in pair.rgb.iter().zip(a.rgb.iter()).zip(b.rgb.iter()) {
        assert!((mix - (x + y) * 0.5).abs() < 1e-6);
    }
    assert_ne!(a.after.pixels, b.after.pixels);
}

#[test]
#[ignore = "requires optics-cuda, CUDA and cuFFT on device zero"]
fn cuda_native_rgb_render_matches_the_cpu_detector_and_plan() {
    let (mut p, assets) = scene(Input::Slide);
    p.wave.mask.preset = Preset::Vortex;
    let cpu = run(&p, &assets, Options::default());
    let gpu = run(
        &p,
        &assets,
        Options {
            cuda: true,
            ..Default::default()
        },
    );
    let report = gpu.accelerator.unwrap();
    assert_eq!(report.transforms, 6, "{report:?}");
    assert!(report.fallback.is_none());
    assert!(
        cpu.rgb
            .iter()
            .zip(gpu.rgb.iter())
            .all(|(a, b)| (a - b).abs() < 1e-6)
    );
    assert_eq!(cpu.after.pixels, gpu.after.pixels);
}

#[test]
fn native_jones_quarter_wave_plate_generates_circular_light_before_the_viewing_analyzer() {
    let (mut p, assets) = scene(Input::Slide);
    let wave = &mut p.wave;
    wave.polarized.jones = true;
    wave.polarized.launch.angle_deg = 45.;
    wave.polarized.pupil.delay_nm = 137.5;
    wave.polarized.analyze = true;
    wave.polarized.detector.ellipticity_deg = -45.;
    let out = run(&p, &assets, Options::default());
    let map = out.map.unwrap();
    let simulation = map.simulation.unwrap();
    assert_eq!(simulation.source, None);
    assert_eq!(simulation.wavelengths_nm, [650., 550., 450.]);
    for (i, px) in map.pixels.iter().enumerate() {
        let rgb = out.rgb[((i % 35) as u32, (i / 35) as u32)].0;
        for (band, nm) in simulation.wavelengths_nm.into_iter().enumerate() {
            let sine = (std::f64::consts::TAU * 137.5 / nm).sin() as f32;
            let v = px.i[band] * sine;
            assert!((px.v[band] - v).abs() < 2e-6);
            assert!((rgb[band] - 0.5 * (px.i[band] - v)).abs() < 2e-6);
        }
        assert!(rgb[1] < 1e-6);
    }
    assert!(map.pixels.iter().any(|p| p.v[1] > 0.5));
}

#[test]
fn input_drawings_follow_source_coordinates_at_all_native_padding_factors() {
    for (input, vector, retain) in [
        (Input::Slide, false, false),
        (Input::Slide, true, true),
        (Input::Emitter, false, false),
        (Input::Emitter, false, true),
    ] {
        let (mut p, assets) = scene(input);
        p.wave.polarized.jones = vector;
        p.wave.width_mm = 3.5;
        let original = run(&p, &assets, Options::default());
        p.wave.object_mask.strokes.push(Stroke {
            points: vec![[0.7, -0.2]],
            radius_mm: 0.16,
            amplitude: 0.5,
            conjugate: false,
            ..Default::default()
        });
        for padding in [1., 1.5, 4.] {
            let filtered = run(
                &p,
                &assets,
                Options {
                    padding,
                    retain,
                    ..Default::default()
                },
            );
            for (x, y, gain) in [(24, 7, 0.25), (10, 11, 1.), (17, 9, 1.)] {
                for channel in 0..3 {
                    let expected = original.rgb[(x, y)][channel] * gain;
                    assert!((filtered.rgb[(x, y)][channel] - expected).abs() < 1e-6);
                    if retain {
                        let p = filtered.map.as_ref().unwrap().pixels[(y * 35 + x) as usize];
                        assert!((p.i[channel] - expected).abs() < 1e-6);
                    }
                }
            }
        }
    }
}

#[test]
fn unpolarized_native_point_splits_into_opposite_circular_orders_without_requesting_a_map() {
    let (mut p, mut assets) = scene(Input::Emitter);
    p.nm = 550.;
    let s = &mut p.wave;
    s.rgb = false;
    let pitch = s.width_mm / 35.;
    s.polarized.pupil.delay_nm = p.nm * 0.5;
    let t = &mut s.polarized.pupil.pattern;
    t.orientation = clip_optics::relay::polarized::Orientation::Grating;
    t.period_mm = s.relay.lenses[0].focal(p.nm) * p.nm * 1e-6 / (pitch * 4.);
    let mut src = image::RgbaImage::new(35, 19);
    src.put_pixel(17, 9, image::Rgba([255; 4]));
    assets.photo = Some((TextureId::Managed(16), Arc::new(src)));
    let print = run(&p, &assets, Options::default());
    let map = print.map.unwrap();
    let [a, b] = [13, 21].map(|x| map.pixels[x + 9 * 35].v[1]);
    assert!((a * b + 0.25).abs() < 1e-6);
    for (x, y, v) in print.rgb.enumerate_pixels() {
        let expected = if y == 9 && (x == 13 || x == 21) {
            0.5
        } else {
            0.
        };
        assert!((v[1] - expected).abs() < 1e-6, "({x}, {y}) {:?}", v);
    }
}

#[test]
fn partial_polarization_and_source_share_reach_the_original_pixel_detector() {
    let (mut p, assets) = scene(Input::Slide);
    let s = &mut p.wave;
    s.coherent = 0.38;
    s.illumination.profile = clip_optics::illumination::Profile::Pair;
    s.polarized.jones = true;
    s.polarized.degree = 0.28;
    s.polarized.analyze = true;
    s.polarized.detector.angle_deg = 90.;
    let options = Options::default();
    assert_eq!(Plan::new(&p, &assets, options).unwrap().exposures, 3);
    let result = run(&p, &assets, options);
    let states = result.map.unwrap();
    let pixels = &assets.photo.unwrap().1;
    for ((p, rgb), state) in pixels.pixels().zip(result.rgb.pixels()).zip(&states.pixels) {
        for (k, incident) in source::linear(p.0).into_iter().enumerate() {
            assert!((state.i[k] - incident).abs() < 1e-6);
            assert!((state.q[k] - 0.28 * incident).abs() < 1e-6);
            assert!((rgb[k] - 0.36 * incident).abs() < 1e-6);
        }
    }
}

#[test]
fn sampling_errors_and_finite_jones_images_match_at_native_and_preview_pitch() {
    use super::super::display::View;
    let (mut p, mut a) = scene(Input::StokesEmitter);
    p.nm = 540.;
    let s = &mut p.wave;
    s.rgb = false;
    s.width_mm = 0.768;
    s.samples = 64;
    s.padding = 1;
    s.relay.model = Model::Fresnel;
    for l in &mut s.relay.lenses {
        l.focal_mm = 16.;
        l.radius_mm = 0.31;
    }
    s.relay.lenses[1].offsets_mm[1] = 0.6;
    s.probes.cycle = 4;
    s.polarized.pupil.delay_nm = 135.;
    s.polarized.analyze = true;
    s.polarized.detector.ellipticity_deg = 35.;
    let pixels = (0..4096)
        .map(|i| Pixel {
            i: [0.5 + 0.2 * (i as f32).cos(); 3],
            q: [0.13; 3],
            u: [0.1; 3],
            v: [-0.09; 3],
            confidence: 1.,
        })
        .collect();
    a.map = Some((
        TextureId::Managed(41),
        Arc::new(LightMap::new([64; 2], pixels, Origin::MeasuredFull)),
    ));
    let small = process::render(
        &egui::Context::default(),
        s,
        &a,
        p.nm,
        Default::default(),
        &false.into(),
    )
    .unwrap();
    assert!(small.tile(View::SamplingError).is_some() && small.tile(View::Psf).is_none());
    let error = small.uncertainty.as_ref().unwrap();
    let before = small.ensemble.as_ref().unwrap();
    let options = Options::default();
    let plan = Plan::new(&p, &a, options).unwrap();
    assert_eq!(plan.exposures, 8);
    let print = run(&p, &a, options);
    assert_eq!(print.noise.len(), 1);
    assert!(print.noise[0].1 > 0.);
    let native = print.map.unwrap();
    let sigma = print.error.unwrap();
    let decoded =
        image::load_from_memory_with_format(&tiff(&sigma).unwrap(), image::ImageFormat::Tiff)
            .unwrap();
    assert_eq!(decoded.as_rgb32f().unwrap(), sigma.as_ref());
    for (i, pixel) in native.pixels.iter().enumerate() {
        let j = plan.layout.detector(i, true);
        for (x, y) in pixel.state(Some(0)).into_iter().zip(before[j]) {
            assert!((x - y).abs() < 2e-6, "pixel {i}: {x} {y}");
        }
        let [x, y] = [(i % 64) as u32, (i / 64) as u32];
        assert!((f64::from(print.rgb[(x, y)][0]) - small.detected[j]).abs() < 2e-6);
        assert!((sigma[(x, y)][0] - error.sigma[j]).abs() < 1e-6);
    }
}

#[test]
fn native_phase_average_blends_directional_energy_and_scales_its_uncertainty() {
    for polarized in [false, true] {
        let (mut p, a) = scene(Input::Slide);
        p.wave.polarized.jones = polarized;
        p.wave.polarized.degree = 0.37;
        p.wave.relay.model = Model::Angular;
        p.wave.probes.cycle = 4;
        p.wave.illumination.profile = clip_optics::illumination::Profile::Pair;
        let options = Options::default();
        let full = run(&p, &a, options);
        assert!(full.error.is_none());
        p.wave.coherent = 0.;
        let points = run(&p, &a, options);
        p.wave.coherent = 0.3;
        assert_eq!(Plan::new(&p, &a, options).unwrap().exposures, 10);
        let blend = run(&p, &a, options);
        for ((x, u), v) in blend.rgb.iter().zip(full.rgb.iter()).zip(points.rgb.iter()) {
            assert!((x - (0.3 * u + 0.7 * v)).abs() < 1e-6);
        }
        for (x, y) in blend
            .error
            .unwrap()
            .iter()
            .zip(points.error.unwrap().iter())
        {
            assert!((x - 0.7 * y).abs() < 1e-6);
        }
    }
}
