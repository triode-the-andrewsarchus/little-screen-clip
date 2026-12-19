use super::super::input;
use super::*;
use image::{ImageBuffer, Rgb};

const INPUT: [f64; 4] = [0.65, 0.21, -0.10, 0.08];

fn synthetic(ctx: &Context) -> Capture {
    let mut options = Options {
        count: 6,
        full_stokes: true,
        linear: true,
        align: false,
        pitch_um: 3.76,
        recover_clipped: true,
        ..Default::default()
    };
    options.analyzer[3].angle = 131.;
    options.analyzer[4].leakage = 0.007;
    options.analyzer[5].exposure = 1.05;
    options.analyzer[4].black = [0.013, 0.009, 0.014];
    options.analyzer[5].delay = [88., 90., 92.];
    options.analyzer[1].noise_scale = [0.75, 1., 1.9];
    options.manual[4].offset = [0.31, -0.49];
    let mut shots: Shots = options
        .instrument()
        .into_iter()
        .enumerate()
        .map(|(i, a)| {
            let values = std::array::from_fn(|c| a.predict(c, INPUT));
            let native = match i {
                0 => Native::Byte(ImageBuffer::from_pixel(
                    32,
                    24,
                    Rgb(values.map(|v| (255. * v).round() as u8)),
                )),
                1 => Native::Word(ImageBuffer::from_pixel(
                    32,
                    24,
                    Rgb(values.map(|v| (65535. * v).round() as u16)),
                )),
                _ => Native::Float(Arc::new(ImageBuffer::from_pixel(
                    32,
                    24,
                    Rgb(values.map(|v| v as f32)),
                ))),
            };
            Some(
                Shot::prepare(
                    ctx,
                    format!("frame {i}"),
                    native,
                    Recording::Camera,
                    &false.into(),
                )
                .unwrap(),
            )
        })
        .collect();
    // An inactive, previously loaded seventh slot stays local.
    shots.push(shots[0].clone());
    Capture {
        options,
        shots,
        ..Default::default()
    }
}

fn fit(ctx: &Context, shots: Shots, options: Options, request: Request) -> input::Batch {
    let batch = input::run(
        ctx,
        shots,
        options,
        request,
        &false.into(),
        &Default::default(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(batch.error, None);
    batch
}

#[test]
fn mixed_depth_stack_rebuilds_the_same_full_stokes_map_quality_and_calibration() {
    let ctx = Context::default();
    let c = synthetic(&ctx);
    let reference = fit(&ctx, c.shots.clone(), c.options, Request::Original)
        .result
        .unwrap();
    let mut file = tempfile::NamedTempFile::new().unwrap();
    Session::snapshot(&c)
        .write(&mut file, &false.into())
        .unwrap();
    let loaded = fit(
        &ctx,
        vec![],
        Options::default(),
        Request::Session(Some(file.path().to_owned())),
    );
    assert_eq!(loaded.options, c.options);
    assert_eq!(loaded.shots.len(), 6);
    assert_eq!(loaded.result.unwrap().map.pixels, reference.map.pixels);
    let result = fit(&ctx, loaded.shots, loaded.options, Request::Original)
        .result
        .unwrap();
    assert_eq!(result.map.pixels, reference.map.pixels);
    assert_eq!(result.map.pitch_mm, Some(0.00376));
    assert!(result.map.quality.len() > 100);
    for (actual, expected) in result.map.quality.iter().zip(&reference.map.quality) {
        assert_eq!(actual.residual, expected.residual);
        assert_eq!(actual.confidence, expected.confidence);
        assert_eq!(actual.consistency, expected.consistency);
    }
    for k in 0..3 {
        for (v, target) in result.map.pixels[10].state(Some(k)).into_iter().zip(INPUT) {
            assert!((v - target).abs() < 0.004, "{k} {v} vs {target}");
        }
    }
}

#[test]
fn calibration_alone_has_no_frame_data_and_preserves_inactive_slots() {
    let ctx = Context::default();
    let mut c = synthetic(&ctx);
    c.settings_only = true;
    let session = Session::snapshot(&c);
    let mut bytes = Vec::new();
    session.write(&mut bytes, &false.into()).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("frame 0"));
    let calibration = Session::read(
        &ctx,
        &mut bytes.as_slice(),
        bytes.len() as u64,
        &false.into(),
    )
    .unwrap();
    assert!(calibration.shots.iter().all(Option::is_none));
    let (applied, options) = calibration.apply(c.shots.clone());
    assert_eq!(options, c.options);
    assert_eq!(applied.len(), 7);
    for (a, b) in applied.iter().zip(&c.shots) {
        assert!(Arc::ptr_eq(a.as_ref().unwrap(), b.as_ref().unwrap()));
    }
}

#[test]
fn virtual_frames_stay_virtual_after_file_and_calibration_round_trips() {
    let ctx = Context::default();
    let mut c = synthetic(&ctx);
    c.shots.truncate(6);
    Arc::get_mut(c.shots[0].as_mut().unwrap())
        .unwrap()
        .recording = Recording::Virtual(None);
    let session = Session::snapshot(&c);
    assert!(session.info().exposures[0].as_ref().unwrap().simulated);
    let mut file = tempfile::NamedTempFile::new().unwrap();
    session.write(&mut file, &false.into()).unwrap();
    let batch = fit(
        &ctx,
        vec![],
        Options::default(),
        Request::Session(Some(file.path().to_owned())),
    );
    let map = batch.result.unwrap().map;
    assert_eq!(map.origin, clip_optics::archive::Origin::Generated);
    assert!(map.source_name().contains("Virtual"));
    assert!(map.incident(0).is_none());
    let settings = Session {
        shots: vec![None; 6],
        options: batch.options,
    };
    let (shots, options) = settings.apply(batch.shots);
    let again = fit(&ctx, shots, options, Request::Process);
    assert_eq!(again.result.unwrap().map.source_name(), map.source_name());
}
