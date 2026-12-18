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
    let [a, b] = [&photo, &Assets::default()]
        .map(|assets| source::object(&s, assets, 550., None, &false.into()).unwrap());
    assert_eq!(a.samples(), b.samples());
    s.input = Input::Slide;
    let slide = source::object(&s, &photo, 550., None, &false.into()).unwrap();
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
    for kind in [Demo::Michelson, Demo::Etalon] {
        s.experiment = Experiment::preset(kind);
        let expected = if kind == Demo::Etalon {
            let r = s.experiment.reflectivity;
            (1. - r) / (1. + r)
        } else {
            0.5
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
        assert!(r.detected.iter().all(|v| (*v - expected).abs() < 1e-12));
        assert!((r.observed(Plane::Output, 17)[0] - expected).abs() < 1e-12);
        for p in [Plane::Intermediate, Plane::Second] {
            let data = r.plane(p).unwrap();
            let (_, j) = archive::decode_field(&data.encode(p).unwrap()).unwrap();
            assert_eq!(j.components()[0].samples(), data.field().samples());
        }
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
                    lab.sidebar(left, p, photo, None, save, &Assets::default());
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

fn measured_assets(id: u64, state: [f32; 4]) -> Assets {
    let [i, q, u, v] = state.map(|a| [a; 3]);
    let pixel = super::super::capture::solve::Pixel {
        i,
        q,
        u,
        v,
        confidence: 1.,
    };
    let map = LightMap::new(
        [48, 24],
        vec![pixel; 48 * 24],
        archive::Origin::MeasuredLinear,
    );
    Assets {
        map: Some((TextureId::Managed(id), Arc::new(map))),
        ..Default::default()
    }
}

#[test]
fn an_emitter_has_uniform_fourier_irradiance_and_no_spurious_complex_export() {
    let mut s = Settings {
        samples: 64,
        padding: 1,
        input: Input::StokesEmitter,
        ..Default::default()
    };
    let assets = measured_assets(1, [1., 0., 1., 0.]);
    s.polarized.pupil.delay_nm = 137.5;
    s.polarized.detector.ellipticity_deg = -45.;
    s.polarized.analyze = true;
    let ctx = egui::Context::default();
    let frame = render(&ctx, &s, &assets, 550., Default::default(), &false.into()).unwrap();
    let index = 32 * 64 + 32;
    assert!(frame.detected[index] < 1e-12);
    let spectrum = frame.plane(Plane::Spectrum).unwrap().field();
    assert!(spectrum.samples().windows(2).all(|a| a[0] == a[1]));
    let before = frame.observed(Plane::Spectrum, index);
    let after = frame.observed(Plane::Filtered, index);
    assert!(before[0] > 0.);
    assert!((before[2] / before[0] - 1.).abs() < 1e-12);
    assert!((after[3] / before[0] - 1.).abs() < 1e-12);
    let masked = frame.plane(Plane::Filtered).unwrap().field();
    assert!((after[0] / masked.samples()[index].norm_sqr() - 1.).abs() < 1e-12);
    for v in [View::Input, View::Log, View::Filtered, View::Output] {
        assert!(!frame.exportable_plane(v));
    }
    for v in [View::InputPhase, View::Phase, View::OutputPhase] {
        assert!(frame.tile(v).is_none());
    }
    for v in [
        View::Circular,
        View::Polarization,
        View::Psf,
        View::Mtf,
        View::MaskPhase,
    ] {
        assert!(frame.tile(v).is_some());
    }
    let actual = frame.observed(Plane::Output, index);
    assert!((actual[3] - 1.).abs() < 1e-12);
    assert_eq!(frame.observed(Plane::Object, index), [1., 0., 1., 0.]);
    assert!(frame.observed(Plane::Object, 2)[0] < 1e-12);
    let detector = frame.output_light.unwrap();
    let encoded = detector.map.encode().unwrap();
    let decoded = LightMap::decode(&encoded).unwrap();
    let meta = decoded.simulation.unwrap();
    assert_eq!(meta.source, Some(archive::Origin::MeasuredLinear));
    assert_eq!(decoded.origin, archive::Origin::Generated);
    assert!((decoded.pitch_mm.unwrap() - s.width_mm / 64.).abs() < 1e-14);
    assert_eq!(meta.wavelengths_nm, [550.; 3]);
    assert_eq!(decoded.pixels[index].v, [1.; 3]);

    s.polarized.detector.ellipticity_deg = 45.;
    let positive = render(&ctx, &s, &assets, 550., frame.cache, &false.into()).unwrap();
    assert!((positive.detected[index] - 1.).abs() < 1e-12);
    let negative = measured_assets(2, [1., 0., -1., 0.]);
    let changed = render(&ctx, &s, &negative, 550., positive.cache, &false.into()).unwrap();
    assert!(changed.detected[index] < 1e-12);
}

#[test]
fn analyzer_slide_is_an_explicit_new_field_and_may_illuminate_the_experiments() {
    let mut s = Settings {
        input: Input::AnalyzerSlide,
        samples: 64,
        padding: 1,
        ..Default::default()
    };
    let light = measured_assets(77, [2., 2., 0., 0.]);
    for (angle, intensity) in [(0., 2.), (45., 1.), (90., 0.)] {
        s.analyzer = angle;
        let f = source::object(&s, &light, 550., None, &false.into()).unwrap();
        assert!((f.samples()[32 * 64 + 32].norm_sqr() - intensity).abs() < 1e-12);
    }
    let ctx = egui::Context::default();
    s.mode = Mode::Experiment;
    s.object_beam = true;
    s.analyzer = 0.;
    s.rgb = true;
    let frame = render(&ctx, &s, &light, 550., Default::default(), &false.into()).unwrap();
    let output = frame.output_light.unwrap();
    let sim = output.map.simulation.unwrap();
    assert!(sim.rgb);
    assert_eq!(sim.wavelengths_nm, s.wavelengths);
    assert!(LightMap::decode(&output.map.encode().unwrap()).is_ok());
    s.input = Input::StokesEmitter;
    assert!(render(&ctx, &s, &light, 550., Default::default(), &false.into()).is_err());
}

#[test]
fn extended_illumination_shows_mean_fourier_and_image_power_after_mask_edits() {
    use clip_optics::illumination::{Profile, Source};
    let ctx = egui::Context::default();
    let mut s = Settings {
        input: Input::Formula,
        amplitude: "1".into(),
        phase: "0".into(),
        samples: 64,
        padding: 1,
        width_mm: 1.,
        ..Default::default()
    };
    let mut cache = Default::default();
    for (profile, fraction) in [
        (Profile::Point, 1.),
        (Profile::Pair, 1.),
        (Profile::Pair, 0.45),
    ] {
        s.illumination = Source {
            profile,
            radius: 1.1,
            ..Default::default()
        };
        s.coherent = fraction;
        let r = render(&ctx, &s, &Assets::default(), 550., cache, &false.into()).unwrap();
        let simple = profile == Profile::Point;
        assert_eq!(r.tile(View::Phase).is_some(), simple);
        assert_eq!(r.tile(View::OutputPhase).is_some(), simple);
        assert_eq!(r.exportable_plane(View::Filtered), simple);
        assert!(r.exportable_plane(View::MaskPhase));
        assert!(r.detected.iter().all(|v| (*v - 1.).abs() < 5e-12));
        let f = r.plane(Plane::Spectrum).unwrap().field();
        assert!((f.power() - 1.).abs() < 1e-10);
        let center = 32 * 64 + 32;
        let plus = f.samples()[center + 2].norm_sqr();
        let minus = f.samples()[center - 2].norm_sqr();
        assert!((plus - minus).abs() < 1e-8);
        assert!((plus > f.samples()[center].norm_sqr()) != simple);
        cache = r.cache;
    }
    s.mask.preset = Preset::PhaseOnly;
    assert!(process::validate(&s).is_err());
    s.mask.preset = Preset::Knife;
    let r = render(&ctx, &s, &Assets::default(), 550., cache, &false.into()).unwrap();
    let filtered = r.plane(Plane::Filtered).unwrap().field();
    let out = r.plane(Plane::Output).unwrap().field();
    assert!((filtered.power() - out.power()).abs() < 1e-10);
    assert!(out.power() > 0.4 && out.power() < 0.6);
}

#[test]
fn cached_analyzer_rebuilds_only_output_and_difference_and_matches_full_rgb_propagation() {
    let assets = measured_assets(108, [1., 0.33, -0.87, 0.]);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let ctx = egui::Context::default();
    for (input, extended) in [
        (Input::StokesEmitter, false),
        (Input::Formula, false),
        (Input::Formula, true),
    ] {
        let mut p = Project::default();
        let s = &mut p.wave;
        s.input = input;
        s.rgb = true;
        s.samples = 64;
        s.padding = 1;
        s.mask.preset = Preset::HighPass;
        s.mask.radius_mm = 0.18;
        s.relay.lenses[1].dispersion = 0.11;
        s.polarized.jones = true;
        s.polarized.launch.angle_deg = 45.;
        s.polarized.pupil.action = clip_optics::relay::polarized::Action::Reference;
        s.polarized.pupil.delay_nm = 93.;
        if extended {
            s.illumination.profile = clip_optics::illumination::Profile::Pair;
            s.polarized.degree = 0.64;
            s.coherent = 0.7;
        }
        let compute =
            |s: &Settings| render(&ctx, s, &assets, 550., Default::default(), &cancel).unwrap();
        let before = compute(s);
        let base = job::Key::new(&p, &assets);
        p.wave.polarized.analyze = true;
        p.wave.polarized.detector.angle_deg = 33.;
        p.wave.polarized.detector.ellipticity_deg = -21.;
        p.wave.normalize = false;
        p.wave.exposure = 1.;
        assert!(base.same_arrival(&job::Key::new(&p, &assets)));
        let updated = before.reanalyze(&ctx, &p.wave, &cancel).unwrap();
        let rebuilt = compute(&p.wave);
        assert!(updated.reanalyzed);
        assert_eq!(updated.detected, rebuilt.detected);
        assert_eq!(updated.difference, rebuilt.difference);
        assert_ne!(updated.detected, before.detected);
        for tile in &updated.tiles {
            let prev = before.tile(tile.view).unwrap();
            assert_eq!(
                Arc::ptr_eq(&tile.pixels, &prev.pixels),
                !matches!(tile.view, View::Output | View::Difference)
            );
            assert_eq!(tile.pixels, rebuilt.tile(tile.view).unwrap().pixels);
        }
        let output = updated.plane(Plane::Output).unwrap().field();
        assert_eq!(
            output.samples(),
            rebuilt.plane(Plane::Output).unwrap().field().samples()
        );
        assert!(Arc::ptr_eq(
            &updated.output_light.unwrap().map,
            &before.output_light.as_ref().unwrap().map
        ));
        assert!(before.reanalyze(&ctx, &p.wave, &true.into()).is_err());
        p.wave.mask.radius_mm = 0.19;
        assert!(!base.same_arrival(&job::Key::new(&p, &assets)));
        p.wave.mask.radius_mm = 0.18;
        p.wave.polarized.pupil.delay_nm = 94.;
        assert!(!base.same_arrival(&job::Key::new(&p, &assets)));
    }
}

#[test]
fn object_phase_and_amplitude_change_the_cached_incident_field_and_erase_cleanly() {
    use clip_optics::mask::paint::Ink;
    let mut s = Settings {
        samples: 64,
        padding: 1,
        input: Input::Formula,
        amplitude: "1".into(),
        phase: "0".into(),
        ..Default::default()
    };
    let ctx = egui::Context::default();
    let assets = Assets::default();
    let cancel = false.into();
    let mut cache = process::Cache::default();
    let dc = 32 * 64 + 32;
    let mut previous_peak = None;
    for (ink, z) in [
        (None, C::from(1.)),
        (Some(Ink::Phase), C::new(0., 1.)),
        (Some(Ink::Amplitude), C::new(0., 0.5)),
        (Some(Ink::Restore), C::from(1.)),
    ] {
        if let Some(ink) = ink {
            s.object_mask.strokes.push(Stroke {
                points: vec![[0., 0.]],
                radius_mm: 0.25,
                conjugate: false,
                phase_deg: 90.,
                amplitude: 0.5,
                ink,
                ..Default::default()
            });
        }
        let frame = render(&ctx, &s, &assets, 550., cache, &cancel).unwrap();
        assert_eq!(frame.tile(View::Transparency).is_some(), ink.is_some());
        assert_eq!(frame.tile(View::SheetPhase).is_some(), ink.is_some());
        let field = frame.plane(Plane::Object).unwrap().field();
        assert!((field.samples()[dc] - z).norm() < 1e-12);
        assert!((frame.detected[dc] - z.norm_sqr()).abs() < 1e-11);
        let spectrum = frame.plane(Plane::Spectrum).unwrap().field();
        let peak = spectrum.samples()[dc].norm_sqr();
        if let Some(previous) = previous_peak {
            assert_ne!(previous, peak);
        }
        previous_peak = Some(peak);
        cache = frame.cache;
    }
}

#[test]
fn independent_emission_is_sensitive_to_object_attenuation_but_blind_to_its_phase() {
    let mut s = Settings {
        samples: 64,
        padding: 1,
        input: Input::StokesEmitter,
        ..Default::default()
    };
    let assets = measured_assets(5, [1., 0.6, 0.8, 0.]);
    s.object_mask.preset = Preset::Formula;
    s.object_mask.amplitude_expr = "0.5".into();
    s.object_mask.phase_expr = "14*x+y".into();
    let r = render(
        &egui::Context::default(),
        &s,
        &assets,
        550.,
        Default::default(),
        &false.into(),
    )
    .unwrap();
    assert!(r.exportable_plane(View::SheetPhase));
    assert!(!r.exportable_plane(View::Input));
    assert!(r.tile(View::SheetPhase).is_some());
    assert!(r.tile(View::InputPhase).is_none());
    for plane in [Plane::Object, Plane::Output] {
        let light = r.observed(plane, 32 * 64 + 32);
        for (actual, expected) in light.into_iter().zip([0.25, 0.15, 0.2, 0.]) {
            assert!((actual - expected).abs() < 1e-7);
        }
    }
    s.object_mask.preset = Preset::Matched;
    assert!(!s.valid());
}

#[test]
fn independent_probe_cache_tracks_launch_and_reuses_mask_side_fields() {
    let mut s = Settings {
        samples: 64,
        padding: 1,
        coherent: 0.26,
        input: Input::Formula,
        ..Default::default()
    };
    s.relay.model = Model::Fresnel;
    s.polarized.jones = true;
    s.probes.cycle = 2;
    let ctx = egui::Context::default();
    let make = |s: &Settings, cache| {
        render(&ctx, s, &Assets::default(), 550., cache, &false.into()).unwrap()
    };
    let first = make(&s, Default::default());
    let original = first.cache.reference_beam().unwrap();
    assert_eq!(original.probes.as_ref().unwrap().cached_count(), 4);
    s.mask.preset = Preset::LowPass;
    s.relay.lenses[1].offsets_mm[1] += 1.5;
    s.polarized.pupil.action = clip_optics::relay::polarized::Action::Reference;
    s.polarized.pupil.delay_nm = 114.;
    s.coherent = 0.4;
    let next = make(&s, first.cache.clone());
    let fresh = make(&s, Default::default());
    assert!(std::ptr::eq(original, next.cache.reference_beam().unwrap()));
    assert_eq!(next.detected, fresh.detected);
    assert_eq!(next.ensemble, fresh.ensemble);
    assert_ne!(next.detected, first.detected);
    for which in 0..4 {
        let mut changed = s.clone();
        match which {
            0 => changed.polarized.launch.angle_deg = 36.,
            1 => changed.probes.seed += 7,
            2 => changed.polarized.jones = false,
            _ => changed.relay.lenses[0].center_mm[0] = 0.3,
        }
        let different = make(&changed, first.cache.clone());
        assert!(!std::ptr::eq(
            original,
            different.cache.reference_beam().unwrap()
        ));
        assert_ne!(different.detected, next.detected);
    }
}
