use super::*;
use image::{Rgba, RgbaImage};
use render::{Film, Frame};

pub(super) fn fixture() -> (Project, Photo) {
    let mut p = Project::default();
    p.imaging.active = true;
    p.imaging.frame.edge = 240;
    p.scene[0].half_angle = 60.;
    let image = RgbaImage::from_fn(24, 16, |x, y| {
        Rgba([
            if x < 12 { 128 } else { 24 },
            if y < 8 { 190 } else { 10 },
            if x + y > 20 { 246 } else { 15 },
            255,
        ])
    });
    (
        p,
        Photo {
            id: TextureId::Managed(41),
            raster: Arc::new(image),
            map: None,
            exposure: None,
        },
    )
}

pub(super) fn render(p: &Project, photo: &Photo, cached: Option<Arc<Film>>) -> Frame {
    Frame::new(
        &Context::default(),
        Request::new(p, 0., Some(photo)),
        Some(photo.clone()),
        cached,
        &Progress::default(),
        &false.into(),
    )
    .unwrap()
}

#[test]
fn one_to_one_lens_preserves_channels_and_linear_power_on_the_rear_plate() {
    let (mut p, photo) = fixture();
    p.scene[0].light.power = 3.;
    let frame = render(&p, &photo, None);
    let film = &frame.film;
    assert_eq!(film.detector.size, [240, 160]);
    assert_eq!(film.input, [24, 16]);
    let picture = film.picture(WAVE);
    assert_eq!(picture.lines, RGB);
    assert!((picture.span_mm - 63.).abs() < 1e-10);
    let Signal::Intensity(shot) = &picture.signal else {
        panic!("Expected a scalar camera frame")
    };
    assert!(shot.is_float());
    for (k, band) in film.survey.bands.iter().enumerate() {
        let spots = &band.models[WAVE];
        let power = spots.spots()[4].as_ref().unwrap().power();
        for spot in spots.spots() {
            let actual = spot.as_ref().unwrap().power();
            assert!((actual - 1.).abs() < 1e-10, "{actual}");
        }
        for [u, v] in [[0.1, 0.2], [0.3, 0.8], [0.8, 0.35], [0.6, 0.7]] {
            let q = spots.position([u, v]).unwrap();
            assert!((q[0] - (0.5 - u) * 63.).abs() < 1e-9);
            assert!((q[1] - (0.5 - v) * 42.).abs() < 1e-9);
        }
        let flux = film.views[0].flux[k];
        assert!(
            (flux.transmitted / flux.incident - power).abs() < 2e-6,
            "{flux:?} vs {power}"
        );
        assert!((flux.collected / flux.transmitted - 1.).abs() < 1e-5);
        for (i, j) in [(3, 2), (20, 3), (4, 13), (19, 11)] {
            let (x, y) = (i * 10 + 5, (15 - j) * 10 + 5);
            let ref_pixel = sampling::linear(photo.raster[(i, j)].0);
            let expected = 3. * ref_pixel[k] as f64 * power;
            let geo = film.views[0].rgb[(x, y)].0[k];
            let flat = film.views[1].rgb[(x, y)].0[k];
            let actual = film.views[2].rgb[(x, y)].0[k];
            assert!(
                (f64::from(geo) - expected).abs() < 2e-5,
                "{geo} vs {expected}"
            );
            assert!((flat - actual).abs() < 1e-6);
            assert_eq!(actual, shot.native.pixel(x, y, true)[k]);
        }
    }
    assert!(shot.native.pixel(195, 45, true)[2] > 1.);
}

#[test]
fn changing_exposure_reuses_samples_and_sensor_window_reuses_pupils() {
    let (mut p, photo) = fixture();
    p.rgb = false;
    let first = render(&p, &photo, None);
    p.imaging.frame.exposure = -2.;
    let second = render(&p, &photo, Some(first.film.clone()));
    assert!(Arc::ptr_eq(&first.film, &second.film));
    assert_ne!(first.layers[WAVE].pixels, second.layers[WAVE].pixels);
    p.imaging.frame.crop = true;
    p.imaging.frame.offset = [2., -1.];
    p.imaging.camera.pitch = 3.;
    let crop = render(&p, &photo, Some(second.film.clone()));
    assert!(Arc::ptr_eq(&first.film.survey, &crop.film.survey));
    assert_eq!(crop.film.detector.size, [240, 240]);
    assert_eq!(crop.film.detector.center_mm, [2., -1.]);
    assert!((crop.film.picture(WAVE).span_mm - 0.72).abs() < 1e-10);
    assert_eq!(crop.film.picture(WAVE).lines, vec![550.]);
    let meter = crop.film.views[WAVE].flux[0];
    assert!(meter.collected > 0. && meter.collected < meter.transmitted * 0.01);
    p.scene[1].half = 24.;
    let stop = render(&p, &photo, Some(crop.film.clone()));
    assert!(!stop.reused);
    assert!(stop.film.survey.plate_gain < crop.film.survey.plate_gain);
}

#[test]
fn cancellation_limits_and_unsupported_components_are_explicit() {
    let (mut p, photo) = fixture();
    let evaluate = |p: &Project, cancel: bool| {
        Frame::new(
            &Context::default(),
            Request::new(p, 0., Some(&photo)),
            Some(photo.clone()),
            None,
            &Progress::default(),
            &cancel.into(),
        )
        .err()
        .unwrap()
    };
    assert_eq!(evaluate(&p, true), "Cancelled");
    p.imaging.frame.grid = 13;
    p.imaging.frame.pupil = 512;
    assert!(evaluate(&p, false).contains("224 MiB"));
    p.imaging.frame = FrameSpec::default();
    p.scene
        .insert(1, Part::new(super::super::Kind::Diffuser, 90.));
    assert!(evaluate(&p, false).contains("unsupported"));
    let mut json = serde_json::to_value(p.imaging).unwrap();
    json.as_object_mut().unwrap().remove("frame");
    let mut previous: Settings = serde_json::from_value(json).unwrap();
    assert_eq!(previous.frame, FrameSpec::default());
    assert!(previous.valid());
    previous.frame.grid = 10;
    assert!(!previous.valid());
}

#[test]
fn a_calibrated_source_reaches_all_three_sensors_without_an_srgb_round_trip() {
    use super::super::super::super::capture::{
        ResultImage,
        solve::{Map, Pixel},
    };
    use clip_optics::archive::Origin;
    let (p, mut photo) = fixture();
    let i = [4.5, 1.25, 0.00011];
    let samples = vec![
        Pixel {
            i,
            q: i,
            ..Pixel::default()
        };
        24 * 16
    ];
    let map = Map::new([24, 16], samples, Origin::MeasuredLinear);
    let src = ResultImage::from_map(&Context::default(), map, None);
    photo.map = Some(src.map);
    photo.raster = src.total;
    assert_eq!(photo.raster[(12, 8)].0, [255, 255, 0, 255]);
    assert_eq!(photo.radiance().rgb(12, 8, false), i);
    assert_eq!(photo.radiance().rgb(12, 8, true)[0], 0.);
    let frame = render(&p, &photo, None);
    for view in &frame.film.views {
        let Signal::Intensity(shot) = &view.signal else {
            panic!("Expected a scalar camera frame")
        };
        let measured = shot.native.pixel(120, 80, true);
        for (v, expected) in measured.into_iter().zip(i) {
            assert!((v / expected - 1.).abs() < 0.005, "{v} vs {expected}");
        }
    }
}

#[test]
fn grid_tracks_the_same_object_when_switching_wavelength_and_opening_point_analysis() {
    use egui_kittest::{Harness, kittest::Queryable};
    use std::time::{Duration, Instant};
    let (project, photo) = fixture();
    let mut h =
        Harness::builder()
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .with_size(egui::vec2(1180., 1010.))
            .build_ui_state(
                |ui,
                 (session, p, save, action): &mut (
                    Session,
                    Project,
                    ToolExport,
                    Option<Action>,
                )| {
                    let event = session.show(ui, p, &mut 0., Some(photo.clone()), 960., save);
                    if event.is_some() {
                        *action = event;
                    }
                },
                (Session::default(), project, ToolExport::default(), None),
            );
    for label in [
        "PSF grid",
        "Field pupil 3, 1",
        "Blue",
        "Inspect 486.1 nm PSF",
    ] {
        let start = Instant::now();
        while h.query_by_label(label).is_none() {
            assert!(start.elapsed() < Duration::from_secs(20), "missing {label}");
            std::thread::sleep(Duration::from_millis(6));
            h.step();
        }
        h.get_by_label(label).click();
        h.run_steps(2);
    }
    let Some(Action::Inspect(q, nm)) = &h.state().3 else {
        panic!("Expected a point measurement")
    };
    assert!((q - V::new(31.5, -21.)).norm() < 1e-8);
    assert_eq!(*nm, RGB[2]);

    h.get_by_value("Spot shapes").click();
    h.run_steps(3);
    for label in [
        "MTF vertical",
        "Pixel area",
        "Pin for study",
        "Red",
        "Field pupil 2, 2",
        "Pin for study",
        "Study points · 2",
        "Use in Tolerances",
    ] {
        h.get_by_label(label).click();
        h.run_steps(3);
    }
    let Some(Action::Study(plan)) = &h.state().3 else {
        panic!("Expected study probes")
    };
    assert!(plan.page == super::super::super::Page::Tolerances);
    assert!(plan.contrast && plan.grid == 64);
    assert_eq!(plan.probes.len(), 2);
    for (q, field, nm) in [
        (plan.probes[0], V::new(1.5, -1.), RGB[2]),
        (plan.probes[1], V::zeros(), RGB[0]),
    ] {
        assert_eq!(q.field, field);
        assert_eq!(q.conditions.nm, nm);
        assert!((q.conditions.pixel.width(1.) - 63. / 240.).abs() < 1e-10);
        assert_eq!((q.angle, q.frequency), (90., 40.));
    }
}

#[test]
fn vector_survey_recovers_split_focus_and_rejects_undersized_budgets() {
    use crate::tools::science::optics::bench::presets;
    let (g, k) = presets::SPLIT_SPOT;
    let mut p = presets::make(g, k);
    let run = |p: &Project| {
        let key = Request::new(p, 0., None).sensor.optics;
        survey::Survey::new(key, &Progress::default(), &false.into())
    };
    assert!(p.imaging.frame.polarized);
    p.imaging.frame.polarized = false;
    assert!(run(&p).err().unwrap().contains("Jones"));
    p.imaging.frame.polarized = true;
    p.imaging.frame.pupil = 128;
    p.rgb = false;
    let s = run(&p).unwrap();
    let node = s.bands[0].fields[4].as_ref().unwrap();
    assert!(node.operator_step > 0.01);
    assert!(!node.aliased);
    assert!(s.bands[0].fields.iter().flatten().all(|m| !m.aliased));
    assert!(node.averaging_loss < 1e-9);
    let models = &s.bands[0].models;
    assert!((models[WAVE].spots()[4].as_ref().unwrap().power() - 1.).abs() < 1e-10);
    p.rgb = true;
    p.imaging.frame.grid = 5;
    p.imaging.frame.pupil = 256;
    assert!(run(&p).err().unwrap().contains("224 MiB"));
}

#[test]
fn jones_camera_retains_measured_provenance_and_the_unanalyzed_detector() {
    use crate::tools::science::optics::bench::{
        Kind,
        capture::solve::{Map, Pixel},
    };
    use clip_optics::archive::Origin;
    let (mut p, mut photo) = fixture();
    let s = Pixel {
        i: [2.; 3],
        u: [2.; 3],
        ..Default::default()
    };
    photo.map = Some(Arc::new(Map::new(
        [24, 16],
        vec![s; 24 * 16],
        Origin::MeasuredLinear,
    )));
    p.rgb = false;
    p.imaging.frame.polarized = true;
    let mut retarder = Part::new(Kind::Retarder, 161.);
    retarder.half = 30.;
    retarder.light.axis = 0.;
    retarder.light.delay = p.nm / 4.;
    p.scene.push(retarder);
    let frame = render(&p, &photo, None);
    let picture = frame.film.picture(WAVE);
    let Signal::Stokes(plate) = &picture.signal else {
        panic!("Missing vector detector")
    };
    let map = Map::decode(&plate.map.encode().unwrap()).unwrap();
    assert_eq!(map.origin, Origin::Generated);
    let meta = map.simulation.unwrap();
    assert_eq!(meta.source, Some(Origin::MeasuredLinear));
    assert!(!meta.rgb);
    assert_eq!(meta.wavelengths_nm, [550.; 3]);
    assert!((map.pitch_mm.unwrap() - 0.2625).abs() < 1e-12);
    assert_eq!(map.size, [240, 160]);
    let [i, q, u, v] = map.pixels[80 * 240 + 120].state(None);
    assert!(
        (i - 2.).abs() < 0.01 && q.hypot(u) < 0.01 && v > 0.995 * i,
        "{i} {q} {u} {v}"
    );
    let f = frame.film.views[WAVE].flux[0];
    assert!((f.transmitted / f.incident - 1.).abs() < 1e-5, "{f:?}");
    assert!(f.polarization_adjustment < 1e-4 * f.incident);
    p.imaging.frame.analyze = true;
    let mut sum = 0.;
    for sign in [-1., 1.] {
        p.imaging.frame.analyzer.ellipticity_deg = sign * 45.;
        let projected = render(&p, &photo, Some(frame.film.clone()));
        assert!(Arc::ptr_eq(&projected.film, &frame.film));
        let value = f64::from(projected.visible[WAVE][(120, 80)].0[1]);
        assert!((value - (i + sign * v) / 2.).abs() < 1e-6);
        sum += value;
    }
    assert!((sum - i).abs() < 1e-6);
}
