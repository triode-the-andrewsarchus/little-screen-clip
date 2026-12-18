use super::*;
use clip_optics::illumination::Profile;

fn target() -> Settings {
    Settings {
        input: Input::Formula,
        amplitude: "0.5 + 0.3*cos(tau*7*x)".into(),
        phase: "0".into(),
        samples: 64,
        padding: 1,
        width_mm: 1.,
        ..Default::default()
    }
}

fn evaluate(s: &Settings) -> Arc<ResultSet> {
    Arc::new(
        process::render(
            &egui::Context::default(),
            s,
            &Assets::default(),
            500.,
            Default::default(),
            &false.into(),
        )
        .unwrap(),
    )
}

#[test]
fn tracing_a_pair_reports_only_the_transmitted_orders_and_keeps_the_filter() {
    let mut lab = Lab::default();
    lab.explore_pair([[0.35, 0.], [-0.35, 0.]], 0.045);
    let mut s = target();
    let original = serde_json::to_vec(&s).unwrap();
    let selection = lab.frequency.window;
    let ctx = egui::Context::default();
    let frame = evaluate(&s);
    let req = Request {
        source: Arc::downgrade(&frame),
        window: selection,
        mix: Default::default(),
    };
    let readings = req.render(&ctx, &frame, &s, None, &false.into()).unwrap();
    let g = s.grid(500.).unwrap();
    for (i, &p) in readings.samples.iter().enumerate() {
        let wave = 0.3 * (std::f64::consts::TAU * 7. * g.xy(i)[0]).cos();
        assert!((p.selected - wave.powi(2)).abs() < 1e-11);
        assert!((p.remainder - 0.25).abs() < 1e-11);
        assert!((p.interference(C::from(1.)) - wave).abs() < 1e-11);
        assert!((p.intensity(C::from(-1.)) - (0.5 - wave).powi(2)).abs() < 1e-11);
    }
    assert_eq!(original, serde_json::to_vec(&s).unwrap());
    s.mask = selection.mask(true);
    let frame = evaluate(&s);
    let (readings, _) = frame.measure_window(&s, selection, &false.into()).unwrap();
    assert!(
        readings
            .iter()
            .all(|v| v.selected < 1e-24 && (v.remainder - 0.25).abs() < 1e-11)
    );
}

#[test]
fn monochromatic_readout_uses_the_reference_channel_for_all_source_models() {
    let mut s = target();
    s.rgb = true;
    s.wavelengths = [610., 490., 430.];
    s.mask.preset = Preset::PhaseContrast;
    s.mask.phase_deg = -40.;
    s.mask.radius_mm = 0.1;
    let cancel = false.into();
    for mode in 0..5 {
        s.polarized.jones = mode == 1 || mode == 4;
        s.polarized.analyze = s.polarized.jones;
        s.polarized.detector.angle_deg = 26.;
        if mode == 2 {
            s.illumination.profile = Profile::Pair;
        }
        if mode == 3 {
            s.coherent = 0.6;
        }
        if mode == 4 {
            s.polarized.degree = 0.58;
            s.polarized.pupil.action = clip_optics::relay::polarized::Action::Reference;
            s.polarized.launch.angle_deg = 43.;
        }
        let frame = evaluate(&s);
        let (terms, _) = frame
            .measure_window(&s, Window::default(), &cancel)
            .unwrap();
        assert_eq!(frame.central_nm, 490.);
        for (a, &b) in terms.iter().zip(&frame.detected) {
            assert!((a.intensity(C::from(1.)) - b).abs() < 1e-9);
        }
    }
}

#[test]
fn inverted_and_pass_windows_are_complementary_at_every_edge() {
    let g = Grid::new(128, 0.01, 510.).unwrap();
    let cancel = false.into();
    for shape in [Shape::Disk, Shape::Pair, Shape::Annulus, Shape::Rectangle] {
        let mut window = Window {
            shape,
            origin: [0.04, -0.06],
            ..Default::default()
        };
        window.drag([-0.23, 0.11], [0.08, -0.28], g.pitch_mm());
        for feather in [0., 0.04] {
            window.feather = feather;
            let [a, b] =
                [false, true].map(|block| window.mask(block).fixed(g, None, &cancel).unwrap());
            assert!(a.samples().iter().any(|v| v.re > 0.9));
            assert!(b.samples().iter().any(|v| v.re > 0.9));
            for (&a, &b) in a.samples().iter().zip(b.samples()) {
                assert!((a + b - 1.).norm() < 1e-11);
            }
        }
    }
}

#[test]
fn phase_edits_reuse_the_reading_and_source_changes_cannot_deliver_stale_data() {
    let s = target();
    let frame = evaluate(&s);
    let ctx = egui::Context::default();
    let mut ui = Session::default();
    let settle = |ui: &mut Session, frame: &Arc<ResultSet>| {
        let start = std::time::Instant::now();
        loop {
            ui.tick(&ctx, frame, &s);
            assert!(ui.error.is_none());
            if ui.current {
                break;
            }
            assert!(start.elapsed().as_secs() < 15);
            std::thread::sleep(Duration::from_millis(5));
        }
        ui.reading.as_ref().unwrap().samples.clone()
    };
    let first = settle(&mut ui, &frame);
    ui.mix.phase = 110.;
    let second = settle(&mut ui, &frame);
    assert!(Arc::ptr_eq(&first, &second));
    ui.window.radius = 0.56;
    ui.tick(&ctx, &frame, &s);
    assert!(!ui.current);
    let next = evaluate(&s);
    let last = settle(&mut ui, &next);
    assert!(!Arc::ptr_eq(&first, &last));
    assert!(
        ui.reading
            .as_ref()
            .unwrap()
            .request
            .source
            .ptr_eq(&Arc::downgrade(&next))
    );
    ui.suspend();
    assert!(ui.reading.is_none() && !ui.current);
}

#[test]
fn finite_ensemble_replays_the_same_phases_during_frequency_isolation() {
    for polarized in [true, false] {
        let mut s = target();
        s.polarized.jones = polarized;
        s.polarized.degree = 0.7;
        s.polarized.pupil.delay_nm = 120.;
        s.polarized.analyze = polarized;
        s.coherent = 0.26;
        s.probes.cycle = 4;
        s.relay.model = Model::Fresnel;
        let frame = evaluate(&s);
        let win = Window::default();
        let (points, _) = frame.measure_window(&s, win, &false.into()).unwrap();
        let mut selected = s.clone();
        selected.mask = win.mask(false);
        // A scalar gate commutes with a uniform delay on the second axis.
        let actual = evaluate(&selected);
        for ((c, total), isolate) in points
            .iter()
            .zip(&frame.detected)
            .zip(actual.detected.iter())
        {
            assert!((c.intensity(C::from(1.)) - total).abs() < 1e-9);
            assert!((c.selected - isolate).abs() < 1e-9);
        }
    }
}
