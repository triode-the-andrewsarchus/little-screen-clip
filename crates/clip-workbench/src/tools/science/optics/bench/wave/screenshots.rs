//! Optional offscreen views of the actual interactive bench, including its
//! theme, pointer handling and background preview pipeline. No desktop or
//! running instance is needed. Set LSC_OPTICS_SCREENSHOTS to the output path.
use super::super::super::photo::Photo;
use super::*;
use egui::vec2;
use egui_kittest::{Harness, kittest::Queryable};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Workshop {
    bench: Bench,
    photo: Photo,
    save: ToolExport,
}
impl Workshop {
    fn show(&mut self, ui: &mut Ui) {
        let h = ui.available_height();
        self.bench
            .show(ui, h, &mut self.save, &mut self.photo, None);
    }
}

fn capture(h: &mut Harness<'_, Workshop>, name: &str) {
    h.run_steps(3);
    let start = Instant::now();
    while h.state().bench.wave.job.busy
        || h.state().bench.wave.job.draft
        || (h.state().bench.wave.panel == Pane::Explore && !h.state().bench.wave.frequency.current)
    {
        assert!(
            start.elapsed() < Duration::from_secs(90),
            "wave preview timed out"
        );
        std::thread::sleep(Duration::from_millis(16));
        h.step();
    }
    let job = &h.state().bench.wave.job;
    assert!(job.error.is_none(), "{:?}", job.error);
    h.run_steps(2);
    let dir = PathBuf::from(
        std::env::var_os("LSC_OPTICS_SCREENSHOTS").expect("set a screenshot output directory"),
    );
    std::fs::create_dir_all(&dir).unwrap();
    h.render()
        .unwrap()
        .save(dir.join(format!("{name}.png")))
        .unwrap();
}

fn workshop(w: Workshop) -> Harness<'static, Workshop> {
    Harness::builder()
        .with_size(vec2(1280., 850.))
        .with_render_cursor(false)
        .with_context_setup(|ctx| {
            clip_ui::ui_ext::configure_workbench_style(ctx);
            let palette =
                crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
            crate::ui_appearance::apply_visuals(ctx, &palette);
        })
        .build_ui_state(|ui, w: &mut Workshop| w.show(ui), w)
}

fn folded_example(label: &str) -> Harness<'static, Workshop> {
    let mut w = Workshop::default();
    w.bench.project.wave.active = true;
    w.bench.project.wave.mode = Mode::Train;
    let mut h = workshop(w);
    h.run_steps(3);
    h.get_by_label("Folded paths").click();
    h.run_steps(3);
    h.get_by_label(label).click();
    h.hover_at(egui::pos2(850., 21.));
    h
}

fn port_fraction(h: &Harness<'_, Workshop>) -> f64 {
    h.state()
        .bench
        .wave
        .job
        .result
        .as_ref()
        .unwrap()
        .port_fraction
        .unwrap()
}

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_folded_paths() {
    let mut h = folded_example("Michelson");
    capture(&mut h, "folded");
    assert!(port_fraction(&h) > 0.96);
    h.get_by_label("+λ/4").click();
    h.hover_at(egui::pos2(850., 21.));
    capture(&mut h, "folded-dark");
    assert!(port_fraction(&h) < 1e-6);
    h.get_by_label("Restore").click();
    h.run_steps(2);
    let mirror = h.get_by_label("Select Plane mirror 3").rect().center();
    super::super::drag_between(&mut h, mirror, mirror + vec2(0., 44.));
    assert!((h.state().bench.project.scene[2].angle.to_radians() - 0.00044).abs() < 1e-9);
    h.hover_at(egui::pos2(850., 21.));
    capture(&mut h, "folded-fringes");
    h.set_size(vec2(680., 490.));
    capture(&mut h, "folded-small");
    h.set_size(vec2(1280., 850.));
    h.run_steps(3);
    h.get_by_label("Mach–Zehnder").click();
    h.hover_at(egui::pos2(850., 21.));
    capture(&mut h, "folded-mz");
    h.get_by_role_and_label(egui::Role::Button, "7 · Beam probe")
        .click();
    h.run_steps(2);
    h.get_by_label("Before / after").click();
    capture(&mut h, "folded-probe");
    assert!(port_fraction(&h) < 1e-10);
}

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_workbench() {
    let mut w = Workshop::default();
    w.bench.project.wave.active = true;
    w.bench.project.wave.mask.preset = Preset::LowPass;
    let mut h = workshop(w);
    capture(&mut h, "relay");
    h.set_size(vec2(680., 490.));
    capture(&mut h, "narrow");
    h.set_size(vec2(1280., 850.));
    h.run_steps(4);
    let previous = h.state().bench.project.wave.clone();
    for (example, name) in [
        ("Separate two textures", "texture"),
        ("Reveal transparent cells", "phase"),
        ("Split detail by color", "color"),
        ("Find a repeated motif", "matched"),
        ("Cancel the background", "jones"),
        ("Write in phase", "drawing"),
    ] {
        h.get_by_label("Try a 4f experiment").click();
        h.run_steps(3);
        h.get_by_label(example).click();
        h.hover_at(egui::pos2(940., 52.));
        capture(&mut h, name);
        if name == "texture" {
            trace_frequencies(&mut h);
        }
        if name == "drawing" {
            phase_drawing(&mut h);
        }
        if name == "jones" {
            h.get_by_label("Parallel").click();
            capture(&mut h, "jones-parallel");
            assert!(h.state().bench.wave.job.result.as_ref().unwrap().reanalyzed);
            assert_eq!(
                h.state().bench.project.wave.polarized.detector.angle_deg,
                45.
            );
            h.get_by_label("Crossed").click();
            h.run_steps(3);
            assert_eq!(
                h.state().bench.project.wave.polarized.detector.angle_deg,
                -45.
            );
        }
        if name == "phase" {
            let lab = &mut h.state_mut().bench.wave;
            lab.panel = Pane::Measure;
            lab.display.focus = display::View::InputPhase;
            lab.display.layout = display::Layout::Detail;
            h.run_steps(3);
            h.get_by_label("Ruler").click();
            h.run_steps(3);
            super::super::drag_between(&mut h, egui::pos2(588., 365.), egui::pos2(990., 593.));
            h.run_steps(3);
            assert!(h.state().bench.project.wave.patch.is_none());
            h.get_by_label("OPD · nm").click();
            h.run_steps(2);
            h.get_by_label("Unwrap phase").click();
            h.hover_at(egui::pos2(944., 52.));
            capture(&mut h, "ruler");
            h.state_mut().bench.wave.panel = Pane::Mask;
            h.run_steps(3);
        }
    }
    h.state_mut().bench.project.wave = previous;
    for (kind, name) in [
        (Demo::Young, "young"),
        (Demo::Stress, "stress"),
        (Demo::Michelson, "michelson"),
        (Demo::Etalon, "etalon"),
    ] {
        let s = &mut h.state_mut().bench.project.wave;
        s.mode = Mode::Experiment;
        s.experiment = Experiment::preset(kind);
        capture(&mut h, name);
    }

    h.state_mut().bench.capture.acquire(false);
    h.run_steps(2);
    h.get_by_label("Load sample").click();
    let start = Instant::now();
    h.run_steps(2);
    while h.query_by_label("Load sample").is_some() {
        assert!(
            start.elapsed() < Duration::from_secs(90),
            "capture sample failed"
        );
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    let point = egui::pos2(717., 441.);
    h.hover_at(point);
    h.step();
    h.drag_at(point);
    h.step();
    h.drop_at(point);
    h.hover_at(egui::pos2(938., 84.));
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(14));
        h.step();
    }
    capture(&mut h, "capture");
    h.get_by_label("Fit uncertainty · 1σ").click();
    h.run_steps(3);
    h.hover_at(egui::pos2(938., 84.));
    capture(&mut h, "capture-precision");
    h.get_by_label("Use in 4f").click();
    h.run_steps(3);
    let bench = &mut h.state_mut().bench;
    assert_eq!(bench.project.wave.input, Input::StokesEmitter);
    assert!(!bench.capture.editing);
    bench.project.wave.mask.preset = Preset::LowPass;
    bench.project.wave.polarized.analyze = true;
    bench.project.wave.polarized.pupil.action = clip_optics::relay::polarized::Action::Reference;
    bench.project.wave.polarized.pupil.delay_nm = 137.5;
    bench.project.wave.polarized.detector.angle_deg = 45.;
    capture(&mut h, "polarized");
    let lab = &mut h.state_mut().bench.wave;
    lab.panel = Pane::Measure;
    lab.display.focus = display::View::Log;
    lab.display.sample = Some((display::View::Log, [0.02, 0.]));
    h.run_steps(3);
    h.get_by_label("After mask").click();
    capture(&mut h, "after-mask");
    assert_eq!(
        h.state().bench.wave.display.spectrum,
        display::View::Filtered
    );
    h.get_by_label("Before mask").click();
    h.run_steps(3);
    let probe = &h.state().bench.wave.display;
    assert_eq!(probe.focus, display::View::Log);
    assert_eq!(probe.sample.unwrap().1, [0.02, 0.]);
    let bench = &mut h.state_mut().bench;
    bench.project.wave.input = Input::AnalyzerSlide;
    bench.project.wave.mask.preset = Preset::HighPass;
    bench.project.wave.mask.radius_mm = 0.18;
    bench.wave.panel = Pane::Mask;
    capture(&mut h, "photograph");
    h.get_by_label("Observer…").click();
    until(&mut h, "wave-observer", |h| {
        h.state().bench.observer.current()
    });
    h.get_by_label("Human eye").click();
    until(&mut h, "wave-retina", |h| {
        h.state().bench.observer.current()
    });
    assert!(h.query_by_label("Rendered image").is_some());
    capture(&mut h, "observer-wave");
    h.get_by_label("Back to bench").click();
    h.run_steps(4);
    h.get_by_label("Render").click();
    h.run_steps(3);
    h.get_by_label("Render original pixels").click();
    h.run_steps(3);
    let start = Instant::now();
    while h.query_by_label("Copy rendered photo").is_none() {
        assert!(
            start.elapsed() < Duration::from_secs(90),
            "Original 4f render did not finish"
        );
        std::thread::sleep(Duration::from_millis(25));
        h.step();
    }
    h.get_by_label("Split input").click();
    h.hover_at(egui::pos2(951., 414.));
    capture(&mut h, "native");
    h.set_size(vec2(680., 490.));
    capture(&mut h, "native-small");
    geometric_views(&mut h);
}

fn trace_frequencies(h: &mut Harness<'_, Workshop>) {
    let base = h.state().bench.project.wave.clone();
    h.get_by_label("2").click();
    h.run_steps(3);
    h.get_by_label("Trace pair").click();
    h.hover_at(egui::pos2(955., 51.));
    capture(h, "frequencies");
    let first = h
        .state()
        .bench
        .wave
        .frequency
        .tile(display::View::Recombined)
        .unwrap()
        .pixels
        .clone();
    h.get_by_label("Invert").click();
    h.hover_at(egui::pos2(955., 51.));
    capture(h, "frequencies-inverted");
    assert_ne!(
        first.as_raw(),
        h.state()
            .bench
            .wave
            .frequency
            .tile(display::View::Recombined)
            .unwrap()
            .pixels
            .as_raw()
    );
    assert_eq!(h.state().bench.project.wave, base);
    h.get_by_label("Mask").click();
    h.run_steps(3);
}

fn phase_drawing(h: &mut Harness<'_, Workshop>) {
    use super::process::Plane;
    let before = h.state().bench.project.wave.clone();
    assert_eq!(before.object_mask.strokes.len(), 1);
    let a = egui::pos2(517., 334.);
    let b = egui::pos2(568., 455.);
    super::super::drag_between(h, a, b);
    h.hover_at(egui::pos2(964., 61.));
    capture(h, "drawing-stroke");
    let after = h.state().bench.project.wave.clone();
    assert!(after.patch.is_none());
    assert_eq!(after.mask, before.mask);
    assert_eq!(after.object_mask.strokes.len(), 2);
    let frame = h.state().bench.wave.job.result.as_ref().unwrap();
    let field = frame.plane(Plane::Object).unwrap().field();
    let point = after.object_mask.strokes[1].points[0];
    let object = display::nearest(field.grid(), point);
    let detector = display::nearest(field.grid(), point.map(|x| -x));
    let z = field.samples()[object];
    assert!((z.norm_sqr() - 1.).abs() < 1e-12);
    assert!((z.arg().to_degrees() - 25.).abs() < 1e-9);
    assert!(frame.detected[detector] > 1.6);
    h.get_by_label("Undo").click();
    h.run_steps(3);
    assert_eq!(h.state().bench.project.wave, before);
    h.get_by_label("Redo").click();
    h.run_steps(3);
    assert_eq!(h.state().bench.project.wave, after);
    h.get_by_label("Mask").click();
    h.run_steps(3);
}

fn until(
    h: &mut Harness<'_, Workshop>,
    name: &str,
    ready: impl Fn(&Harness<'_, Workshop>) -> bool,
) {
    h.run_steps(3);
    let start = Instant::now();
    while !ready(h) {
        if start.elapsed() > Duration::from_secs(120) {
            capture(h, &format!("timeout-{name}"));
            panic!("Timed out at {name}");
        }
        std::thread::sleep(Duration::from_millis(16));
        h.step();
    }
}

fn geometric_views(h: &mut Harness<'_, Workshop>) {
    use super::super::{drag_between, imaging, presets};
    let bench = &mut h.state_mut().bench;
    bench.install(presets::make(2, 11));
    h.set_size(vec2(1280., 850.));
    h.run_steps(3);
    let point = egui::pos2(842., 551.);
    drag_between(h, point, point);
    h.hover_at(egui::pos2(720., 94.));
    h.run_steps(3);
    h.get_by_label("Reflected").click();
    h.run_steps(3);
    assert!(h.state().bench.ray_inspector.exit_arrow().is_some());
    capture(h, "brewster");
    assert!(h.state().bench.ray_inspector.selected().is_some());
    h.set_size(vec2(680., 490.));
    capture(h, "brewster-small");
    let bench = &mut h.state_mut().bench;
    bench.install(presets::make(5, 4));
    bench.project.scene[3].half = 4.8;
    bench.project.imaging.active = true;
    bench.project.imaging.rays = 16;
    bench.project.rgb = false;
    bench.page = imaging::Page::Quality;
    h.set_size(vec2(1280., 850.));
    h.run_steps(3);
    h.get_by_label("Hybrid · wave PSF").click();
    until(h, "refocus", |h| {
        h.query_by_label("Min RMS focus").is_some()
    });
    h.get_by_label("Min RMS focus").click();
    for (page, name) in [
        ("Point spread", "hybrid"),
        ("Pupil & OPD", "pupil"),
        ("Transfer", "mtf"),
        ("Field & focus", "survey"),
        ("Ray fans", "fans"),
        ("Image comparison", "comparison"),
    ] {
        h.run_steps(2);
        h.get_by_label(page).click();
        until(h, name, |h| {
            h.query_by_label_contains("Strehl ").is_some()
                && h.query_by_label_contains("Calculating pupil").is_none()
        });
        capture(h, name);
    }
    assert!(h.query_by_label("With aberrations").is_some());
    h.set_size(vec2(680., 490.));
    capture(h, "comparison-small");
    h.set_size(vec2(1280., 850.));
    h.run_steps(2);
    h.get_by_label("Bench").click();
    until(h, "plate", |h| {
        h.query_by_label_contains("of rays received").is_some()
    });
    capture(h, "plate");
    h.get_by_label("Observer…").click();
    until(h, "plate-observer", |h| h.state().bench.observer.current());
    h.get_by_label("Pixel microscope").click();
    h.run_steps(4);
    h.get_by_label("Rendered image").click();
    until(h, "plate-microscope", |h| {
        h.state().bench.observer.current()
    });
    capture(h, "observer-plate");
    h.get_by_label("Fit display").click();
    until(h, "panel-fit", |h| h.state().bench.observer.current());
    capture(h, "panel-fit");
    h.get_by_label("Average fine detail").click();
    until(h, "panel-averaged", |h| h.state().bench.observer.current());
    capture(h, "panel-averaged");
    h.get_by_label("Back to bench").click();
    h.run_steps(4);
    let point = egui::pos2(1046., 710.);
    drag_between(h, point, point);
    h.hover_at(egui::pos2(956., 77.));
    until(h, "trace", |h| {
        h.state().bench.preview.detector_path().is_some()
    });
    capture(h, "trace");
    h.get_by_label("Toward source").click();
    h.run_steps(3);
    h.get_by_label("Reflected").click();
    capture(h, "trace-interface");
    h.get_by_label("Toward plate").click();
    h.run_steps(3);
    h.set_size(vec2(680., 490.));
    capture(h, "trace-small");
    h.get_by_label("Photos").click();
    h.run_steps(24);
    capture(h, "trace-photos");
    h.get_by_label("Apparatus").click();
    h.run_steps(24);
    assert!(h.state().bench.preview.detector_path().is_some());
}

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_patterned_pupil() {
    use super::super::drag_between;
    let mut w = Workshop::default();
    w.bench.project.wave.active = true;
    let mut h = workshop(w);
    h.run_steps(4);
    for (label, view) in [
        ("Turn spin into a vortex", "qplate"),
        ("Separate circular states", "orders"),
        ("Paint a wave plate", "waveplate"),
    ] {
        h.get_by_label("Try a 4f experiment").click();
        h.run_steps(3);
        h.get_by_label(label).click();
        h.hover_at(egui::pos2(850., 21.));
        capture(&mut h, view);
        let before = h.state().bench.project.wave.clone();
        drag_between(&mut h, egui::pos2(787., 679.), egui::pos2(833., 716.));
        h.hover_at(egui::pos2(850., 21.));
        capture(&mut h, &format!("{view}-edited"));
        let after = &h.state().bench.project.wave;
        if view == "waveplate" {
            assert_eq!(after.mask.strokes.len(), 2);
            assert_eq!(
                after.mask.strokes[1].ink,
                clip_optics::mask::paint::Ink::Phase
            );
        } else {
            assert_eq!(before.mask, after.mask);
            assert_ne!(
                before.polarized.pupil.pattern,
                after.polarized.pupil.pattern
            );
        }
    }
    h.get_by_label("Try a 4f experiment").click();
    h.run_steps(3);
    h.get_by_label("Switch patterns with polarization").click();
    h.hover_at(egui::pos2(860., 22.));
    capture(&mut h, "two-angles");
    h.get_by_label("Crossed").click();
    capture(&mut h, "two-angles-crossed");
    assert!(h.state().bench.wave.job.result.as_ref().unwrap().reanalyzed);
    h.get_by_label("Input").click();
    h.state_mut().bench.project.wave.polarized.degree = 0.27;
    h.hover_at(egui::pos2(860., 22.));
    capture(&mut h, "two-angles-mixed");
}

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_hybrid_camera() {
    use super::super::imaging;
    let mut w = Workshop::default();
    w.bench.project.imaging.active = true;
    w.bench.page = imaging::Page::Quality;
    w.bench.project.imaging.frame.edge = 480;
    let mut h = workshop(w);
    h.run_steps(3);
    h.get_by_label("Hybrid camera").click();
    until(&mut h, "hybrid-camera", |h| {
        h.query_by_label("Send to 4f").is_some()
    });
    h.get_by_label("Field points").click();
    h.hover_at(egui::pos2(944., 52.));
    capture(&mut h, "hybrid-camera");
    h.get_by_label("Split").click();
    h.run_steps(3);
    h.get_by_label("Ray").click();
    h.hover_at(egui::pos2(944., 52.));
    capture(&mut h, "hybrid-split");
    h.set_size(vec2(680., 490.));
    capture(&mut h, "hybrid-camera-small");
    h.set_size(vec2(1340., 1080.));
    h.run_steps(3);
    h.get_by_label("Inspect 546.1 nm PSF").click();
    until(&mut h, "hybrid-picked", |h| {
        h.query_by_label_contains("Strehl ").is_some()
    });
    assert!(h.query_by_label("Picked point").is_some());
    h.get_by_label("Hybrid camera").click();
    until(&mut h, "hybrid-reuse", |h| {
        h.query_by_label("Crop here").is_some()
    });
    h.get_by_label("Crop here").click();
    until(&mut h, "hybrid-crop", |h| {
        h.query_by_label_contains("Reused pupil grid").is_some()
    });
    capture(&mut h, "hybrid-crop");
    h.get_by_label("Whole plate").click();
    until(&mut h, "hybrid-whole", |h| {
        h.query_by_label("Send to 4f").is_some()
    });
    h.get_by_label("Send to 4f").click();
    h.run_steps(4);
    h.set_size(vec2(1280., 850.));
    capture(&mut h, "hybrid-relay");
    let bench = &h.state().bench;
    let s = &bench.project.wave;
    assert!(s.active && s.valid() && s.input == Input::Emitter && s.rgb);
    assert_eq!(s.wavelengths, super::super::plate::RGB);
    assert!((s.width_mm - 56.).abs() < 1e-8);
    assert!(bench.wave.precision.shot.as_ref().unwrap().is_float());

    let mut w = Workshop::default();
    w.bench.install(super::super::presets::make(5, 4));
    let p = &mut w.bench.project;
    p.scene[3].half = 3.5;
    p.scene[0].half = 9.;
    p.rgb = true;
    p.imaging.active = true;
    p.imaging.frame.grid = 5;
    p.imaging.frame.pupil = 128;
    p.imaging.frame.exposure = 3.;
    w.bench.page = imaging::Page::Quality;
    let mut h = workshop(w);
    h.set_size(vec2(1340., 1060.));
    h.run_steps(3);
    h.get_by_label("Hybrid camera").click();
    until(&mut h, "hybrid-grid", |h| {
        h.query_by_label("PSF grid").is_some()
    });
    h.get_by_label("PSF grid").click();
    until(&mut h, "hybrid-spots", |h| {
        h.query_by_label("Field pupil 4, 2").is_some()
    });
    h.get_by_label("Field pupil 4, 2").click();
    h.hover_at(egui::pos2(910., 64.));
    capture(&mut h, "hybrid-spots");
    h.get_by_value("Spot shapes").click();
    h.run_steps(3);
    h.get_by_label("MTF horizontal").click();
    h.get_by_label("Blue").click();
    h.hover_at(egui::pos2(910., 64.));
    capture(&mut h, "hybrid-contrast");
    h.get_by_label("Inspect 486.1 nm PSF");
}

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_light_field() {
    let mut work = Workshop::default();
    work.bench.light_field.open();
    let mut h = workshop(work);
    let show = |h: &mut Harness<'_, Workshop>, name: &str| {
        h.hover_at(egui::pos2(740., 17.));
        until(h, name, |h| h.state().bench.light_field.ready());
        capture(h, name);
    };
    show(&mut h, "angular-near");
    h.get_by_label("Far −10").click();
    show(&mut h, "angular-far");
    h.get_by_label("Disk").click();
    show(&mut h, "angular-disk");
    h.get_by_label("Views").click();
    show(&mut h, "angular-views");
    h.get_by_label("Refocus").click();
    h.run_steps(3);
    h.get_by_label("Analyzer").click();
    show(&mut h, "angular-analyzer");
    h.set_size(vec2(720., 510.));
    show(&mut h, "angular-small");
    h.set_size(vec2(1280., 850.));
    h.run_steps(3);
    h.get_by_label("Use in 4f").click();
    until(&mut h, "angular-relay", |h| {
        h.state().bench.project.wave.active
    });
    capture(&mut h, "angular-relay");
    assert_eq!(h.state().bench.project.wave.input, Input::StokesEmitter);
}

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_stokes_plate() {
    use super::super::{Kind, Part, drag_between};
    let mut work = Workshop::default();
    work.bench.light_field.open();
    let mut h = workshop(work);
    until(&mut h, "initial-focus", |h| {
        h.state().bench.light_field.ready()
    });
    h.get_by_label("Use focus plane").click();
    until(&mut h, "laser-target", |h| {
        !h.state().bench.light_field.editing
    });
    let bench = &mut h.state_mut().bench;
    bench.project.imaging.active = true;
    bench.project.imaging.rays = 8;
    bench.project.scene[2].half = bench.project.scene[0].half;
    let mut retarder = Part::new(Kind::Retarder, 70.);
    retarder.light.delay = 137.5;
    retarder.half = 36.;
    bench.project.scene.insert(1, retarder);
    until(&mut h, "stokes-ready", |h| {
        h.query_by_label_contains("of rays received").is_some()
    });
    capture(&mut h, "stokes-bench");
    h.get_by_label("Stokes plate…").click();
    until(&mut h, "stokes-image", |h| {
        h.query_by_label("Trace pixel").is_some()
    });
    capture(&mut h, "stokes-plate");
    h.get_by_label("Circular").click();
    until(&mut h, "signed-v", |h| {
        h.query_by_label_contains("Updating preview").is_none()
    });
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(10));
        h.step();
    }
    capture(&mut h, "stokes-circular");
    let point = egui::pos2(792., 527.);
    drag_between(&mut h, point, point);
    h.run_steps(4);
    h.hover_at(egui::pos2(1042., 8.));
    capture(&mut h, "stokes-probe");
    h.set_size(vec2(680., 490.));
    capture(&mut h, "stokes-compact");
}

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_sampling_error() {
    let mut w = Workshop::default();
    w.bench.project.wave.active = true;
    let mut h = workshop(w);
    h.run_steps(3);
    h.get_by_label("Try a 4f experiment").click();
    h.run_steps(3);
    h.get_by_label("Separate grain from detail").click();
    h.hover_at(egui::pos2(925., 46.));
    capture(&mut h, "grain");
    let error = |w: &Workshop| {
        let lab = &w.bench.wave;
        let result = lab.job.result.as_ref().unwrap();
        assert!(result.tile(display::View::SamplingError).is_some());
        result.uncertainty.as_ref().unwrap().relative
    };
    let fast = error(h.state());
    h.get_by_label("Optics").click();
    h.run_steps(3);
    h.get_by_label("Balanced").click();
    h.run_steps(2);
    h.get_by_label("Phase sampling").click();
    h.hover_at(egui::pos2(925., 46.));
    capture(&mut h, "grain-balanced");
    let balanced = error(h.state());
    assert!(balanced > 0. && balanced < fast, "{balanced} vs {fast}");
    h.get_by_label("New phases").click();
    h.run_steps(2);
    assert_eq!(h.state().bench.project.wave.probes.seed, 2);
    h.hover_at(egui::pos2(925., 46.));
    h.set_size(vec2(680., 490.));
    capture(&mut h, "grain-small");
    assert_ne!(error(h.state()), balanced);
    h.get_by_label("Error map").click();
    h.run_steps(2);
    assert!(!h.state().bench.wave.display.compare_error);
    h.set_size(vec2(1280., 850.));
    let d = &mut h.state_mut().bench.wave.display;
    d.layout = display::Layout::Detail;
    d.focus = display::View::SamplingError;
    d.sample = Some((d.focus, [0.; 2]));
    h.state_mut().bench.wave.panel = Pane::Measure;
    capture(&mut h, "grain-error");
}

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_virtual_capture() {
    let mut w = Workshop::default();
    w.bench.capture.acquire(false);
    let mut h = workshop(w);
    h.run_steps(2);
    h.get_by_label("Virtual capture").click();
    h.run_steps(3);
    h.get_by_label("Shoot chart").click();
    until(&mut h, "virtual-bracket", |h| {
        h.query_by_label("Recovered RGB").is_some()
    });
    for (button, name) in [
        ("Virtual CPL", "virtual-chart"),
        ("Recovered RGB", "virtual-recovery"),
        ("State error", "virtual-error"),
    ] {
        h.get_by_label(button).click();
        h.hover_at(egui::pos2(1050., 22.));
        until(&mut h, name, |h| h.state().bench.capture.preview_ready());
        capture(&mut h, name);
    }
    let point = egui::pos2(840., 450.);
    h.hover_at(point);
    h.step();
    h.drag_at(point);
    h.step();
    h.drop_at(point);
    h.hover_at(egui::pos2(1050., 22.));
    h.run_steps(4);
    h.get_by_label("Virtual capture · known input");
    capture(&mut h, "virtual-probe");
}

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_phase_design() {
    let mut w = Workshop::default();
    w.bench.project.wave.active = true;
    w.bench.project.wave.samples = 128;
    let mut h = workshop(w);
    capture(&mut h, "design-before");
    h.get_by_label("Design phase").click();
    h.run_steps(3);
    h.get_by_label("Set up point source").click();
    capture(&mut h, "design-point");
    h.get_by_label("Calculate plate").click();
    until(&mut h, "design-solved", |h| {
        h.query_by_label("Apply phase plate").is_some()
    });
    h.hover_at(egui::pos2(1182., 28.));
    capture(&mut h, "design-ring");
    h.get_by_label("Paint").click();
    h.run_steps(3);
    let p = h.get_by_label("Target").rect().center() + vec2(0., 176.);
    for (a, b) in [
        ([-54., 48.], [0., -46.]),
        ([0., -46.], [54., 48.]),
        ([54., 48.], [-54., 48.]),
        ([-24., 20.], [25., 20.]),
    ] {
        super::super::drag_between(&mut h, p + vec2(a[0], a[1]), p + vec2(b[0], b[1]));
    }
    h.get_by_label("Calculate plate").click();
    until(&mut h, "design-drawn", |h| {
        h.query_by_label("Apply phase plate").is_some()
    });
    h.hover_at(egui::pos2(1190., 21.));
    capture(&mut h, "design-painted");
    h.set_size(vec2(680., 490.));
    capture(&mut h, "design-small");
    h.set_size(vec2(1280., 850.));
    h.run_steps(3);
    h.get_by_label("Apply phase plate").click();
    capture(&mut h, "design-applied");
    assert_eq!(
        h.state().bench.project.wave.image_mask,
        ImageMask::PhaseCode
    );
}

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_cavity_benches() {
    let mut h = folded_example("Fabry–Pérot");
    capture(&mut h, "cavity");
    let bright = port_fraction(&h);
    h.get_by_label("Antiresonate").click();
    capture(&mut h, "cavity-dark");
    let dark = port_fraction(&h);
    assert!(bright > 0.8 && dark < 0.2, "{bright} vs {dark}");
    h.get_by_label("1 · Source return").click();
    capture(&mut h, "cavity-return");
    assert!(port_fraction(&h) > 0.8);
    h.get_by_label("Resonate").click();
    h.run_steps(3);
    h.set_size(vec2(680., 490.));
    capture(&mut h, "cavity-small");
    h.set_size(vec2(1280., 850.));
    h.run_steps(3);
    h.get_by_label("Ring").click();
    h.hover_at(egui::pos2(850., 21.));
    capture(&mut h, "ring");
    assert!(port_fraction(&h) > 2.);
    h.get_by_label("8 · Plate").click();
    capture(&mut h, "ring-through");
    assert!(port_fraction(&h) < 1.01);
}

fn split_focus() -> Harness<'static, Workshop> {
    let mut h = workshop(Workshop::default());
    h.run_steps(3);
    h.get_by_label("Layouts").click();
    h.run_steps(3);
    h.get_by_role(egui::Role::TextInput)
        .type_text("split focus");
    h.run_steps(3);
    h.get_by_label("Polarization split focus").click();
    h.run_steps(3);
    assert!(h.state().bench.project.imaging.active);
    let bench = &h.state().bench;
    assert_eq!(
        bench.project.scene[bench.selected].kind,
        super::super::Kind::Retarder
    );
    h.hover_at(egui::pos2(825., 21.));
    h
}

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_jones_camera_pupil() {
    let mut h = split_focus();
    for (control, name) in [
        ("Spot & Stokes", "vector-stokes"),
        ("Pupil matrix", "vector-pupil"),
        ("Phase", "vector-phase"),
        ("Spot matrix", "vector-image"),
    ] {
        h.get_by_label(control).click();
        until(&mut h, name, |h| {
            h.query_by_label_contains("Point flux").is_some()
                && h.query_by_label_contains("Updating Jones").is_none()
        });
        capture(&mut h, name);
    }
    h.set_size(vec2(680., 490.));
    capture(&mut h, "vector-small");
    h.get_by_label("P → P").scroll_to_me();
    h.run_steps(12);
    capture(&mut h, "vector-grid-small");
    h.get_by_label("Local Jones and Mueller matrices")
        .scroll_to_me();
    h.run_steps(12);
    h.get_by_label("Local Jones and Mueller matrices").click();
    h.run_steps(8);
    h.get_by_label("Mueller · I Q U V").scroll_to_me();
    h.run_steps(12);
    capture(&mut h, "vector-matrices-small");
}

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_jones_camera_photo() {
    let mut h = split_focus();
    let scene = h.state().bench.project.scene.clone();
    h.set_size(vec2(1340., 1080.));
    h.run_steps(3);
    h.get_by_label("Hybrid camera").click();
    let ready = |h: &Harness<'_, Workshop>| h.query_by_label("Send Stokes to 4f").is_some();
    until(&mut h, "jones-camera", ready);
    h.get_by_label("Analyzer").click();
    until(&mut h, "jones-analyzer", ready);
    h.hover_at(egui::pos2(810., 21.));
    capture(&mut h, "jones-camera");
    h.get_by_label("Detector polarization").click();
    h.run_steps(8);
    h.get_by_label_contains("Through analyzer ").scroll_to_me();
    h.run_steps(12);
    capture(&mut h, "jones-camera-pixel");
    h.get_by_label("Inspect 546.1 nm PSF").click();
    until(&mut h, "probe-from-camera", |h| {
        h.query_by_label_contains("Point flux").is_some()
    });
    assert!(h.query_by_label("Picked point").is_some());
    h.get_by_label("Hybrid camera").click();
    until(&mut h, "jones-return", ready);
    h.set_size(vec2(680., 490.));
    h.run_steps(6);
    h.get_by_label("Jones · Stokes").scroll_to_me();
    h.run_steps(12);
    capture(&mut h, "jones-camera-small");
    h.set_size(vec2(1280., 850.));
    h.run_steps(6);
    h.get_by_label("Send Stokes to 4f").scroll_to_me();
    h.run_steps(12);
    h.get_by_label("Send Stokes to 4f").click();
    capture(&mut h, "jones-camera-relay");
    let b = &h.state().bench;
    let s = &b.project.wave;
    assert!(s.active && s.valid() && s.input == Input::StokesEmitter && s.rgb);
    let map = &b.wave.camera_plate.as_ref().unwrap().map;
    assert_eq!(Some(s.width_mm), map.span_mm());
    assert_eq!(s.wavelengths, super::super::plate::RGB);
    assert!(b.capture.source().is_none());
    assert!(b.project.scene == scene);
    h.get_by_label("Use bench source").click();
    h.run_steps(4);
    assert!(h.state().bench.wave.camera_plate.is_none());
}

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_jones_camera_study() {
    use super::super::imaging;
    let mut h = split_focus();
    h.set_size(vec2(1340., 990.));
    until(&mut h, "jones-transfer", |h| {
        h.query_by_label("Transfer after analyzer").is_some()
    });
    h.get_by_label("Transfer after analyzer").scroll_to_me();
    h.run_steps(10);
    h.get_by_label("Transfer after analyzer").click();
    h.run_steps(8);
    h.get_by_label("Vertical MTF").scroll_to_me();
    h.run_steps(10);
    h.get_by_label("Vertical MTF").click();
    h.run_steps(3);
    h.get_by_label("Pin for study").click();
    h.run_steps(3);
    h.get_by_label("Study points · 1").click();
    capture(&mut h, "jones-transfer");
    h.get_by_label("Use in Optimize").click();
    h.run_steps(5);
    assert!(h.state().bench.page == imaging::Page::Optimize);
    h.get_by_label("Min. transmission").scroll_to_me();
    h.hover_at(egui::pos2(1201., 49.));
    h.run_steps(12);
    until(&mut h, "jones-plate", |h| {
        h.query_by_label_contains("of rays received").is_some()
    });
    capture(&mut h, "jones-study");
    h.get_by_label("None").scroll_to_me();
    h.run_steps(12);
    h.get_by_label("None").click();
    h.run_steps(4);
    h.get_by_label("Delay at edge ± · nm").scroll_to_me();
    h.run_steps(12);
    h.get_by_label("Axis · °").click();
    h.run_steps(3);
    capture(&mut h, "jones-variables");
    h.get_by_label("64²").scroll_to_me();
    h.run_steps(12);
    h.get_by_label("64²").click();
    h.run_steps(3);
    h.get_all_by_label("Optimize")
        .last()
        .unwrap()
        .scroll_to_me();
    h.run_steps(12);
    h.get_all_by_label("Optimize").last().unwrap().click();
    until(&mut h, "jones-optimized", |h| {
        h.query_by_label("Probe power · %").is_some()
    });
    h.get_by_label("Apply changes");
    until(&mut h, "jones-trial", |h| {
        h.query_by_label_contains("of rays received").is_some()
    });
    capture(&mut h, "jones-optimized");
    h.set_size(vec2(680., 490.));
    h.run_steps(4);
    capture(&mut h, "jones-optimized-small");
    h.get_by_label("Error").click();
    h.run_steps(3);
    h.get_by_label("Changes").click();
    h.run_steps(3);
    h.get_by_label("Changed values");
}

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_portable_project() {
    let mut w = Workshop::default();
    w.bench.project.wave.active = true;
    w.bench.project.wave.input = Input::Slide;
    w.bench.project.wave.mask.preset = Preset::LowPass;
    let mut h = workshop(w);
    until(&mut h, "shared-input", |h| {
        h.state().photo.input.art.is_some()
    });
    h.get_by_label("Portable…").click();
    h.run_steps(4);
    h.get_by_label("Include both ray and wave inputs").click();
    h.hover_at(egui::pos2(920., 48.));
    capture(&mut h, "portable");
    assert!(h.query_by_label_contains("shared photograph").is_some());
    assert!(h.query_by_label("Paste project").is_some());
    h.set_size(vec2(680., 490.));
    h.run_steps(4);
    capture(&mut h, "portable-small");
    assert!(h.query_by_label("Copy project").is_some());
}

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_absorbing_film() {
    use super::super::{Kind, Part};
    let mut w = Workshop::default();
    w.bench.project.scene[0].emission = super::super::Emission::Collimated;
    w.bench.project.scene[0].half = 11.;
    w.bench.project.scene[1] = Part::new(Kind::Slab, 160.);
    w.bench.project.scene[1].angle = 48.;
    w.bench.selected = 1;
    let mut h = workshop(w);
    h.set_size(vec2(1360., 1050.));
    h.run_steps(5);
    h.get_by_label("Thin films").scroll_to_me();
    h.run_steps(12);
    h.get_by_label("Thin films").click();
    h.run_steps(15);
    h.get_by_label("Lossy film").click();
    h.run_steps(3);
    h.get_by_label("Absorption").scroll_to_me();
    h.run_steps(12);
    h.get_by_label("Absorption").click();
    h.run_steps(2);
    let field = h.get_by_label("Incidence").rect().left_center() + vec2(185., 0.);
    super::super::drag_between(&mut h, field, field + vec2(96., 0.));
    h.hover_at(egui::pos2(700., 85.));
    capture(&mut h, "coating");
    h.get_by_label_contains("Layer 1 heat");
    let graph = h.get_by_label("Use on bench").rect().center() - vec2(0., 98.);
    super::super::drag_between(&mut h, graph, graph + vec2(34., 0.));
    h.run_steps(3);
    h.get_by_label("Follow bench");
    h.get_by_label("Use on bench").click();
    h.run_steps(3);
    assert!(!h.state().bench.project.rgb);
    assert!(h.state().bench.project.nm > 590.);
    h.get_by_label("From glass toward air").click();
    h.run_steps(4);
    h.get_by_label("Ψ, Δ").click();
    h.run_steps(4);
    h.set_size(vec2(680., 490.));
    h.run_steps(4);
    h.get_by_label("Use on bench").scroll_to_me();
    h.run_steps(16);
    capture(&mut h, "coating-small");
    let mut mirror = Part::new(Kind::Flat, 160.);
    mirror.finish.metal = true;
    mirror.angle = 34.;
    mirror.film = h.state().bench.project.scene[1].film;
    h.state_mut().bench.project.scene[1] = mirror;
    h.set_size(vec2(1360., 1050.));
    h.run_steps(5);
    h.get_by_label("Ψ, Δ").scroll_to_me();
    h.run_steps(16);
    capture(&mut h, "coated-metal");
    h.get_by_label_contains("Metal heat");
    assert!(h.query_by_label("From glass toward air").is_none());
}

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_spectral_material() {
    use super::super::{Emission, Kind, Part};
    let mut w = Workshop::default();
    w.bench.project.scene[0].emission = Emission::Collimated;
    let mut flat = Part::new(Kind::Flat, 160.);
    flat.finish.metal = true;
    w.bench.project.scene[1] = flat;
    w.bench.selected = 1;
    let mut h = workshop(w);
    h.set_size(vec2(1300., 1020.));
    h.run_steps(4);
    for title in [
        "Surface finish",
        "Optical constants",
        "Gold",
        "Apply spectrum",
    ] {
        h.get_by_label(title).click();
        h.run_steps(15);
    }
    h.hover_at(egui::pos2(510., 120.));
    capture(&mut h, "gold-mirror");
    let part = &h.state().bench.project.scene[1];
    assert_eq!(part.backing(548.6), C::new(0.43, 2.455));
    h.get_by_label("Return to three samples").click();
    h.run_steps(4);
    let part = &h.state().bench.project.scene[1];
    assert_eq!(part.backing(548.6), part.finish.index(548.6));
}

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_observer_and_glow() {
    use super::super::presets;
    let mut w = Workshop::default();
    w.bench.project = presets::make(4, 25);
    let project = w.bench.project.clone();
    let mut h = workshop(w);
    h.run_steps(4);
    h.get_by_label("Glow").click();
    h.hover_at(egui::pos2(820., 65.));
    capture(&mut h, "prism-glow");
    assert!(h.state().bench.glow);
    h.get_by_label("Observer…").click();
    for (button, view) in [
        ("", "webb"),
        ("Remove selected segment", "missing"),
        ("Hubble-like", "hubble"),
        ("Roman-like", "roman"),
        ("Human eye", "eye"),
        ("Squint", "squint"),
        ("Pixel microscope", "stripe"),
        ("Diamond RGBG", "diamond"),
        ("Sharp RGBY", "panel-rgby"),
        ("OLED RWBG", "panel-rwbg"),
        ("CRT dots", "panel-dots"),
        ("CRT slots", "panel-slots"),
        ("CRT grille", "panel-grille"),
        ("Green CRT", "panel-green"),
        ("Amber CRT", "panel-amber"),
        ("Diamond RGBG", "diamond"),
    ] {
        if !button.is_empty() {
            h.get_by_label(button).click();
        }
        until(&mut h, view, |h| h.state().bench.observer.current());
        capture(&mut h, view);
    }
    h.set_size(vec2(690., 490.));
    h.run_steps(4);
    capture(&mut h, "observer-small");
    h.get_by_label("Human eye").click();
    until(&mut h, "return-to-eye", |h| {
        h.state().bench.observer.current()
    });
    assert!(h.query_by_label("Squint").is_some());
    capture(&mut h, "observer-eye-small");
    h.get_by_label("Back to bench").click();
    h.run_steps(4);
    assert!(h.state().bench.project == project);
}
