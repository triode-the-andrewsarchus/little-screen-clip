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
    while h.state().bench.wave.job.busy || h.state().bench.wave.job.draft {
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

#[test]
#[ignore = "requires a headless wgpu adapter and a screenshot destination"]
fn render_workbench() {
    let mut w = Workshop::default();
    w.bench.project.wave.active = true;
    w.bench.project.wave.mask.preset = Preset::LowPass;
    let mut h = Harness::builder()
        .with_size(vec2(1280., 850.))
        .with_render_cursor(false)
        .with_context_setup(|ctx| {
            clip_ui::ui_ext::configure_workbench_style(ctx);
            let palette =
                crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
            crate::ui_appearance::apply_visuals(ctx, &palette);
        })
        .build_ui_state(|ui, w: &mut Workshop| w.show(ui), w);
    capture(&mut h, "relay");
    h.set_size(vec2(680., 490.));
    capture(&mut h, "narrow");
    h.set_size(vec2(1280., 850.));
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
    let bench = &mut h.state_mut().bench;
    bench.project.wave.input = Input::AnalyzerSlide;
    bench.project.wave.mask.preset = Preset::HighPass;
    bench.project.wave.mask.radius_mm = 0.18;
    bench.wave.panel = Pane::Mask;
    capture(&mut h, "photograph");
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
}
