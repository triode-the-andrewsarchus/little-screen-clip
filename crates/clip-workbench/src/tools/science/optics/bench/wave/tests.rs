use super::*;
use display::View;
use egui::{Pos2, Rect, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use process::{Plane, render};

#[test]
fn illumination_is_explicit_and_slides_average_linear_light() {
    let mut s = Settings {
        samples: 64,
        padding: 1,
        ..Default::default()
    };
    let image = RgbaImage::from_fn(128, 128, |x, y| {
        let c = if (x + y) % 2 == 0 { 255 } else { 0 };
        image::Rgba([c, c, c, 255])
    });
    let photo = Assets {
        photo: Some((TextureId::Managed(42), Arc::new(image))),
        ..Default::default()
    };
    let [a, b] =
        [&photo, &Assets::default()].map(|assets| source::object(&s, assets, 550., None).unwrap());
    assert_eq!(a.samples(), b.samples());
    s.input = Input::Slide;
    let slide = source::object(&s, &photo, 550., None).unwrap();
    assert!((slide.samples()[32 * 64 + 32].norm_sqr() - 0.5).abs() < 1e-6);
    s.input = Input::Emitter;
    let ctx = egui::Context::default();
    let r = render(&ctx, &s, &photo, 550., Default::default(), &false.into()).unwrap();
    assert!(r.tile(View::OutputPhase).is_none());
    assert!((r.detected[32 * 64 + 32] - 0.5).abs() < 1e-6);
    s.mask.preset = Preset::PhaseOnly;
    assert!(render(&ctx, &s, &photo, 550., Default::default(), &false.into()).is_err());
}

#[test]
fn complete_wave_project_round_trips_and_section_edits_flow_both_ways() {
    let mut p = Project::default();
    let mut lab = Lab::default();
    let mut ui = Harness::builder()
        .with_size(vec2(460., 900.))
        .build_ui_state(
            |ui, (lab, p): &mut (Lab, Project)| lab.link_controls(ui, p),
            (lab, p),
        );
    ui.get_by_label("Replace section with linked 4f").click();
    ui.run_steps(3);
    (lab, p) = std::mem::take(ui.state_mut());
    assert!(p.wave.linked);
    p.scene[2].half = 0.16;
    p.scene[2].pos.y = -0.05;
    p.scene[1].pos.x += 1.;
    lab.sync_scene(&mut p);
    assert_eq!(p.wave.mask.radius_mm, 0.16);
    assert_eq!(p.wave.mask.center_mm[1], -0.05);
    assert_eq!(p.wave.relay.model, Model::Fresnel);
    assert_eq!(p.wave.relay.lenses[0].offsets_mm, [1., -1.]);
    p.wave.mask.radius_mm = 0.26;
    lab.write_scene(&mut p);
    assert_eq!(p.scene[2].half, 0.26);
    lab.editor.begin(&mut p.wave.mask, [0.1, 0.2], 0.01);
    lab.editor.update(&mut p.wave.mask, [0.2, 0.3], 0.01);
    let json = serde_json::to_vec(&p).unwrap();
    let q = Project::decode(&json).unwrap();
    assert_eq!(p.wave, q.wave);
    p.wave.mask.preset = Preset::Knife;
    lab.write_scene(&mut p);
    assert!(!p.wave.linked && lab.link_error.is_some());
    assert_eq!(p.scene[2].half, 0.26);
}

#[test]
fn drawing_on_the_spectrum_is_physical_reversible_and_updates_the_detector() {
    let s = Settings {
        samples: 64,
        padding: 1,
        ..Default::default()
    };
    let mut h = Harness::builder()
        .with_size(vec2(470., 470.))
        .build_ui_state(
            |ui, (lab, s): &mut (Lab, Settings)| {
                let result = lab
                    .job
                    .result
                    .get_or_insert_with(|| {
                        Arc::new(
                            render(
                                ui.ctx(),
                                s,
                                &Assets::default(),
                                550.,
                                Default::default(),
                                &false.into(),
                            )
                            .unwrap(),
                        )
                    })
                    .clone();
                let rect = Rect::from_min_size(Pos2::new(20., 20.), vec2(400., 421.));
                lab.draw_tile(ui, s, &result, result.tile(View::Log).unwrap(), rect);
            },
            (Lab::default(), s),
        );
    let a = Pos2::new(190., 241.);
    let b = Pos2::new(248., 241.);
    super::super::drag_between(&mut h, a, b);
    let (lab, s) = h.state();
    assert_eq!(s.mask.strokes.len(), 1);
    let points = &s.mask.strokes[0].points;
    assert!(points.len() >= 2 && points[0][0] < 0. && points.last().unwrap()[0] > 0.);
    let result = lab.job.result.as_ref().unwrap();
    let ctx = egui::Context::default();
    let painted = render(
        &ctx,
        s,
        &Assets::default(),
        550.,
        result.cache.clone(),
        &false.into(),
    )
    .unwrap();
    let total = |r: &process::ResultSet| r.detected.iter().sum::<f64>();
    let spectrum = result.plane(Plane::Spectrum).unwrap().field();
    let g = spectrum.grid();
    let dc = g.size() / 2 + g.side() / 2;
    let removed = spectrum.samples()[dc].norm_sqr() * g.pitch_mm().powi(2);
    let detector = painted.plane(Plane::Output).unwrap().field();
    let loss = (total(result) - total(&painted)) * detector.grid().pitch_mm().powi(2);
    assert!(removed > 0. && loss >= removed - 1e-10);
    let transmitted = painted.plane(Plane::Filtered).unwrap().field();
    assert_eq!(transmitted.samples()[dc].norm(), 0.);
    assert!((transmitted.power() - detector.power()).abs() < 1e-10);
    let mut s = s.clone();
    s.mask.strokes.clear();
    let clean = render(
        &ctx,
        &s,
        &Assets::default(),
        550.,
        painted.cache,
        &false.into(),
    )
    .unwrap();
    assert_eq!(clean.detected, result.detected);
    let field = clean.plane(Plane::Output).unwrap();
    let (_, file) = archive::decode_field(&field.encode(Plane::Output).unwrap()).unwrap();
    assert_eq!(file.components()[0].samples(), field.field().samples());
}

#[test]
fn mask_and_exposure_edits_preserve_the_spectrum_but_focal_changes_rescale_it() {
    let s = Settings {
        samples: 64,
        padding: 1,
        ..Default::default()
    };
    let ctx = egui::Context::default();
    let mut cache = process::Cache::default();
    let mut old = Vec::new();
    for n in 0..3 {
        let mut s = s.clone();
        s.mask.preset = Preset::HighPass;
        s.mask.radius_mm += n as f64 * 0.05;
        s.exposure = n as f32;
        if n == 2 {
            s.relay.lenses[0].focal_mm = 70.;
        }
        let frame = render(&ctx, &s, &Assets::default(), 550., cache, &false.into()).unwrap();
        let power = frame.plane(Plane::Spectrum).unwrap().field().grid();
        old.push(power);
        cache = frame.cache;
    }
    assert_eq!(old[0], old[1]);
    assert_ne!(old[1], old[2]);
}

#[test]
fn ensemble_keeps_the_arms_inspectable_and_has_no_detector_phase() {
    let ctx = egui::Context::default();
    let mut s = Settings {
        mode: Mode::Experiment,
        samples: 64,
        padding: 1,
        experiment: Experiment::preset(Demo::Michelson),
        ..Default::default()
    };
    s.experiment.overlap = 0.;
    let r = render(
        &ctx,
        &s,
        &Assets::default(),
        550.,
        Default::default(),
        &false.into(),
    )
    .unwrap();
    assert!(r.tile(View::SecondPhase).is_some());
    assert!(r.tile(View::OutputPhase).is_none());
    assert!(r.detected.iter().all(|v| (*v - 0.5).abs() < 1e-12));
    assert!((r.observed(Plane::Output, 17)[0] - 0.5).abs() < 1e-12);
    for p in [Plane::Intermediate, Plane::Second] {
        let data = r.plane(p).unwrap();
        let (_, j) = archive::decode_field(&data.encode(p).unwrap()).unwrap();
        assert_eq!(j.components()[0].samples(), data.field().samples());
    }
}

#[test]
fn experiment_inspector_and_all_planes_fit_both_workbench_layouts() {
    let mut h = Harness::builder()
        .with_size(vec2(1120., 780.))
        .build_ui_state(
            |ui, (lab, p, photo, save): &mut (Lab, Project, ImageInput, ToolExport)| {
                if lab.job.result.is_none() {
                    lab.job.result = Some(Arc::new(
                        render(
                            ui.ctx(),
                            &p.wave,
                            &Assets::default(),
                            p.nm,
                            Default::default(),
                            &false.into(),
                        )
                        .unwrap(),
                    ));
                }
                layout::split(ui, 610., 302., |left, right| {
                    lab.sidebar(left, p, photo, None, save);
                    lab.show_result(right, p, 610.);
                });
            },
            (
                Lab::default(),
                {
                    let mut p = Project::default();
                    p.wave = Settings {
                        mode: Mode::Experiment,
                        samples: 64,
                        padding: 1,
                        ..Default::default()
                    };
                    p
                },
                ImageInput::default(),
                ToolExport::default(),
            ),
        );
    h.get_by_label("All planes").click();
    h.run_steps(2);
    assert!(h.state().0.display.layout == display::Layout::All);
    h.get_by_label("Inspect").click();
    h.run_steps(2);
    assert!(h.state().0.panel == Pane::Measure);
    h.set_size(vec2(610., 450.));
    h.run_steps(2);
    h.get_by_label("Detail").click();
    h.run_steps(2);
    assert!(h.state().0.display.layout == display::Layout::Detail);
}

#[test]
fn independent_bands_are_sampled_at_the_same_detector_coordinate() {
    let g = Grid::new(64, 0.01, 550.).unwrap();
    let samples = (0..g.size()).map(|i| g.xy(i)[0] + 0.5).collect::<Vec<_>>();
    let i = g.size() / 2 + g.side() / 2 + 4;
    assert!((display::resample(&samples, g, i, 1.125) - 0.545).abs() < 1e-12);
    assert_eq!(display::resample(&samples, g, 0, 2.), 0.);
}

#[test]
fn adjustable_independent_lines_keep_the_green_diagnostics_even_with_duplicate_wavelengths() {
    let ctx = egui::Context::default();
    let mut s = Settings {
        input: Input::Formula,
        amplitude: "nm / 1000".into(),
        phase: "0".into(),
        samples: 64,
        padding: 1,
        rgb: true,
        wavelengths: [660., 532., 660.],
        normalize: false,
        ..Default::default()
    };
    let mut cache = Default::default();
    for mode in [Mode::Relay, Mode::Experiment] {
        s.mode = mode;
        s.object_beam = true;
        let r = render(&ctx, &s, &Assets::default(), 420., cache, &false.into()).unwrap();
        assert_eq!(r.central_nm, 532.);
        let data = r.plane(Plane::Object).unwrap();
        assert!((data.stokes(0)[0] - 0.532f64.powi(2)).abs() < 1e-10);
        if mode == Mode::Relay {
            let [red, green, blue, _] = r.tile(View::Output).unwrap().pixels[(32, 32)].0;
            assert!(red > green && red == blue);
        }
        cache = r.cache;
    }
    s.wavelengths[1] = f64::NAN;
    assert!(!s.valid());
}

#[test]
fn physical_probes_follow_resolution_changes_and_related_planes() {
    let draft = Grid::new(128, 0.01, 532.).unwrap();
    let high = Grid::new(512, 0.0025, 532.).unwrap();
    let mut d = display::Display {
        sample: Some((View::Input, [0.11, -0.13])),
        ..Default::default()
    };
    for grid in [draft, high] {
        let [x, y] = grid.xy(d.probe(View::InputPhase, grid).unwrap());
        assert!((x - 0.11).abs().max((y + 0.13).abs()) < 1e-12);
    }
    assert!(d.probe(View::Log, draft).is_none());
    d.sample = Some((View::Log, [0.08, 0.04]));
    assert_eq!(d.probe(View::Mask, high), d.probe(View::Phase, high));
    d.sample = Some((View::Mask, [3., 2.]));
    assert!(d.probe(View::Mask, high).is_none());
}
