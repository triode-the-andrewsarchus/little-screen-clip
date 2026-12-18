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
        let tiff = render::tiff(&out.rgb).unwrap();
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
