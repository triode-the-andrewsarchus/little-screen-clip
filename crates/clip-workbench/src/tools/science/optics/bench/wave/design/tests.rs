use super::super::process::render;
use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use image::Rgba;
use std::time::{Duration, Instant};

fn await_design(s: &mut Session, ctx: &Context) {
    let start = Instant::now();
    while s.job.busy() {
        if let Some(v) = s.job.poll(ctx) {
            s.result = Some(v);
        }
        assert!(
            start.elapsed() < Duration::from_secs(25),
            "waiting for the trial"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(s.job.error.is_none(), "{:?}", s.job.error);
}

#[test]
fn applied_phase_and_history_restore_the_same_calibrated_prediction() {
    let mut lab = Lab::default();
    let mut s = Settings {
        samples: 64,
        ..Default::default()
    };
    lab.point_relay(&mut s);
    s.relay.lenses[1].focal_mm = 125.;
    s.mask.strokes.push(Stroke {
        points: vec![[0.; 2]],
        ink: Ink::Phase,
        phase_deg: 91.,
        conjugate: false,
        radius_mm: 0.36,
        ..Default::default()
    });
    s.mask.preset = Preset::LowPass;
    s.mask.radius_mm = 0.48;
    let ctx = Context::default();
    let render_frame = |s: &Settings, lab: &Lab| {
        let assets = Assets {
            mask: lab.plate_pixels(s),
            ..Default::default()
        };
        render(&ctx, s, &assets, 537., Default::default(), &false.into()).unwrap()
    };
    let original = Arc::new(render_frame(&s, &lab));
    assert!((original.plane(Plane::Object).unwrap().field().power() - 1.).abs() < 1e-12);
    lab.design.observe(Some(&original));
    lab.design.goal.pattern = Pattern::Photo;
    lab.design.goal.options.iterations = 12;
    let photo = RgbaImage::from_fn(15, 23, |x, y| {
        if y < 6 && x > 9 {
            Rgba([255; 4])
        } else {
            Rgba([0, 0, 0, 255])
        }
    });
    lab.design.target.install(ImageArtwork::new(&ctx, photo));
    lab.design.compute(&ctx, &s, &original);
    await_design(&mut lab.design, &ctx);
    let result = lab.design.result.as_ref().unwrap();
    let peak = result
        .target
        .iter()
        .map(|v| v.unwrap_or(0.))
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
        .0;
    assert!(peak % 64 > 32 && peak / 64 < 32);
    let prediction = result.power.clone();
    let grid = result.output;
    let mut undo = egui::util::undoer::Undoer::<Settings>::default();
    undo.add_undo(&s);
    lab.apply_design(&mut s);
    assert!(s.mask.plate_after_paint);
    assert_eq!(s.image_mask, ImageMask::PhaseCode);
    let expected = s.clone();
    undo.add_undo(&s);
    let sync = |lab: &mut Lab, s: &mut Settings| {
        let mut frame = ctx.run_ui(Default::default(), |ui| lab.sync_image_plate(ui, s));
        frame.textures_delta.clear();
    };
    s = undo.undo(&s).unwrap().clone();
    sync(&mut lab, &mut s);
    assert!(lab.mask_input.art.is_none());
    s = undo.redo(&s).unwrap().clone();
    sync(&mut lab, &mut s);
    assert_eq!(s, expected);
    let frame = render_frame(&s, &lab);
    let out = frame.plane(Plane::Output).unwrap().field();
    assert_eq!(out.grid(), grid);
    let total: f64 = frame.detected.iter().sum();
    for (observed, want) in frame.detected.iter().zip(prediction) {
        assert!((observed / total - want).abs() < 1e-13);
    }
}

#[test]
fn changing_the_field_or_target_retires_results_and_late_trials() {
    let mut session = Session::default();
    let ctx = Context::default();
    let s = Settings {
        samples: 64,
        padding: 1,
        ..Default::default()
    };
    let new = || {
        Arc::new(
            render(
                &ctx,
                &s,
                &Assets::default(),
                550.,
                Default::default(),
                &false.into(),
            )
            .unwrap(),
        )
    };
    let a = new();
    session.observe(Some(&a));
    session.compute(&ctx, &s, &a);
    session.observe(Some(&new()));
    assert!(!session.job.busy() && session.result.is_none());
    session.observe(Some(&a));
    session.compute(&ctx, &s, &a);
    await_design(&mut session, &ctx);
    assert!(session.result.is_some());
    session.changed();
    assert!(session.result.is_none() && session.dirty);
}

#[test]
fn painting_a_goal_in_both_workbench_sizes_uses_the_shared_stroke_editor() {
    for shape in [egui::vec2(352., 364.), egui::vec2(930., 704.)] {
        let mut session = Session::default();
        session.goal.pattern = Pattern::Paint;
        let mut h = Harness::builder()
            .with_size(shape)
            .build_ui_state(|ui, s: &mut Session| s.canvas(ui, shape.y - 20.), session);
        h.run_steps(3);
        let pos = h.get_by_label("Target").rect().center() + egui::vec2(0., 85.);
        h.hover_at(pos);
        h.step();
        h.drag_at(pos);
        h.step();
        h.hover_at(pos + egui::vec2(26., -13.));
        h.step();
        h.drop_at(pos + egui::vec2(26., -13.));
        h.run_steps(2);
        assert_eq!(h.state().paint.canvas.strokes.len(), 1);
        assert!(h.state().paint.canvas.strokes[0].points.len() >= 2);
        assert!(h.state().dirty);
    }
}

#[test]
fn phase_code_png_reopens_without_intensity_conversion_or_pixel_shift() {
    use clip_optics::mask::plate::{Bitmap, Plate};
    use std::io::Cursor;
    let size = 16;
    let codes = RgbaImage::from_fn(size, size, |x, y| {
        let k = (x + y * size) as u8;
        Rgba([k, k, k, 255])
    });
    let mut bytes = Cursor::new(Vec::new());
    codes.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    let decoded = image::load_from_memory(bytes.get_ref()).unwrap().to_rgba8();
    let g = Grid::new(size as usize, 0.02347, 532.).unwrap();
    for plate in [None, Some(Plate::aligned(g))] {
        let mask = Bitmap {
            size: [size; 2],
            mode: ImageMask::PhaseCode,
            plate,
            delay_nm: 0.,
        };
        let samples = mask.sample(&decoded, g, &false.into()).unwrap();
        for (j, z) in samples.into_iter().enumerate() {
            let expected = C::from_polar(1., std::f64::consts::TAU * j as f64 / 256.);
            assert!((z - expected).norm() < 1e-12);
        }
    }
}
