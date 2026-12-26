//! Inspect a simulated Stokes camera without overwriting a CPL session.
//! Cancel by dropping the panel. A plate can only be opened from a settled
//! preview, with its matching source cache, ray scene and depth samples.
use super::super::{
    Bench, back_to_bench,
    capture::{Capture, ResultImage, solve::Map},
    data::Import,
    detector::{Parameter, Query, Request},
    plate::polarimeter::Reading,
};
use super::{Frame, Inspection, Key, Preview, Progress, Source};
use crate::tools::art::ToolExport;
use egui::{Context, Ui};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU8, Ordering},
};

struct Image {
    result: ResultImage,
    viewer: Capture,
    pitch: [f64; 2],
    broadband: bool,
    projected: usize,
}

impl Image {
    fn new(ctx: &Context, reading: Reading) -> Self {
        let result = ResultImage::from_map(ctx, reading.map, None);
        let viewer = Capture::detector(result.clone());
        Self {
            result,
            viewer,
            pitch: reading.pitch,
            broadband: reading.broadband,
            projected: reading.projected,
        }
    }
    fn description(&self, ui: &mut Ui) {
        if self.projected > 0 {
            ui.colored_label(ui.visuals().warn_fg_color,format!("{} channel samples exceeded physical bounds and were projected onto the Stokes sphere. Increase ray samples or lower the energy cutoff.",self.projected));
        }
        if self.broadband {
            ui.weak("The recorded wavelengths are band centers. A subsequent 4f relay uses three spectral lines.");
        }
        if self.result.map.pitch_mm.is_none() {
            let [x, y] = self.pitch;
            ui.weak(format!("{:.3} × {:.3} µm pixels · Native export omits scalar pitch. Transfer averages to square pixels.",x*1000.,y*1000.));
        }
    }
}

#[derive(Default)]
pub(super) struct Panel {
    scan: Import<Image>,
    phase: Arc<AtomicU8>,
    progress: Arc<Progress>,
    image: Option<Image>,
    transfer: Import<(ResultImage, bool)>,
    sensor: bool,
    flipped: bool,
}

enum Action {
    Back,
    Trace(Query),
    Transfer(ResultImage, bool),
}

impl Panel {
    fn start(ctx: &Context, key: &Key, frame: &Frame, art: &Source<'_>, flip: bool) -> Self {
        let settings = key.imaging;
        let sensor = settings.active && settings.camera.active;
        let mut panel = Self {
            sensor,
            flipped: flip,
            ..Default::default()
        };
        let scene = key.scene.clone();
        let (quality, single) = (key.target, key.single);
        let cache = frame.cache.clone();
        let depth = frame.depth.clone();
        let map = art.map.cloned();
        let intensity = (!sensor).then(|| frame.linear.clone());
        let phase = panel.phase.clone();
        let progress = panel.progress.clone();
        let ctx = ctx.clone();
        panel.scan.generate(move |cancel| {
            let request = Request {
                scene: &scene,
                input: cache.input(map.as_deref(), depth.as_deref()),
                single,
                quality,
                cancel,
                progress: &progress,
                query: Parameter::I,
            };
            let reading = Reading::scan(request, settings, intensity.as_deref(), flip, |axis| {
                phase.store(axis as u8, Ordering::Relaxed);
            })?;
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            Ok(Image::new(&ctx, reading))
        });
        panel
    }

    fn status(&self, ui: &mut Ui) {
        if let Some(msg) = &self.scan.error {
            ui.colored_label(ui.visuals().warn_fg_color, msg);
            return;
        }
        let (stage, value, total) = self.progress.read();
        let axis = ["I", "Q", "U", "V"][usize::from(self.phase.load(Ordering::Relaxed))];
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.27);
            ui.heading(format!("Integrating Stokes {axis}"));
            if total > 0 {
                ui.add(
                    egui::ProgressBar::new(value as f32 / total as f32)
                        .desired_width(316.)
                        .text(format!("{stage}  {value} / {total}")),
                );
            } else {
                ui.spinner();
            }
            ui.weak("Back to bench cancels this calculation.");
        });
    }

    fn header(&mut self, ui: &mut Ui) -> Option<Action> {
        ui.horizontal_wrapped(|ui| {
            if back_to_bench(ui) {
                return Some(Action::Back);
            }
            ui.heading("Stokes plate");
            let image = self.image.as_ref()?;
            if self.transfer.busy() {
                ui.spinner();
                ui.label("Resampling for transfer…");
                return None;
            }
            let query = image.viewer.selection(self.flipped);
            let enabled = query.is_some() && !self.sensor;
            if ui
                .add_enabled(enabled, egui::Button::new("Trace pixel"))
                .on_disabled_hover_text(if self.sensor {
                    "Disable the electronic sensor to trace native plate coordinates."
                } else {
                    "Click a pixel first."
                })
                .on_hover_text(
                    "Trace this color at the selected detector pixel. Luma uses the green channel.",
                )
                .clicked()
            {
                return query.map(Action::Trace);
            }
            for (relay, title) in [(false, "Use as source"), (true, "Send to 4f")] {
                if !ui.button(title).clicked() {
                    continue;
                }
                if image.result.map.pitch_mm.is_some() {
                    return Some(Action::Transfer(image.result.clone(), relay));
                }
                let ctx = ui.ctx().clone();
                let map = image.result.map.clone();
                let pitch = image.pitch;
                self.transfer.generate(move |cancel| {
                    let square = square_pixels(&map, pitch, cancel)?;
                    Ok((ResultImage::from_map(&ctx, square, None), relay))
                });
            }
            None
        })
        .inner
    }

    fn show(&mut self, ui: &mut Ui, save: &mut ToolExport) -> Option<Action> {
        if self.scan.busy() {
            self.image = self.scan.poll(ui.ctx());
        }
        if self.transfer.busy()
            && let Some((light, relay)) = self.transfer.poll(ui.ctx())
        {
            return Some(Action::Transfer(light, relay));
        }
        if let Some(action) = self.header(ui) {
            return Some(action);
        }
        if let Some(error) = &self.transfer.error {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        }
        ui.weak("Simulated before the sensor · Each ray uses projected bench Z as S and k × S as P.")
            .on_hover_text("Independent directions add as Stokes vectors in this reference. A physical analyzer at large incidence angles can have a different response.");
        let Some(image) = &mut self.image else {
            self.status(ui);
            return None;
        };
        image.description(ui);
        let aspect = (image.pitch[1] / image.pitch[0]) as f32;
        image.viewer.viewer(ui, save, aspect);
        None
    }
}

/// Preserve the coarser pitch, averaging only along the denser axis. Field
/// extent changes by at most half an output sample from rounding.
fn square_pixels(source: &Map, pitch: [f64; 2], cancel: &AtomicBool) -> Result<Map, String> {
    let step = pitch[0].max(pitch[1]);
    let size =
        std::array::from_fn(|i| (f64::from(source.size[i]) * pitch[i] / step).round() as u32);
    if size.iter().any(|&n| n < 2) {
        return Err(
            "This aspect ratio needs a larger plate resolution for square-pixel transfer.".into(),
        );
    }
    let pixels = source
        .camera_samples(size, false, cancel)
        .ok_or("Cancelled")?;
    let mut map = Map::new(size, pixels.into_owned(), source.origin);
    map.pitch_mm = Some(step);
    map.simulation = source.simulation;
    Ok(map)
}

impl Preview {
    pub(super) fn polarimeter_button(&mut self, ui: &mut Ui, art: &Source<'_>) {
        let ready = self.ready_frame().zip(self.key.as_ref());
        let button = ui.add_enabled(ready.is_some(),egui::Button::new("Stokes plate…"))
            .on_hover_text("Integrate all four polarization components at the receiving plate. Includes circular polarization generated along the way. Uses up to four ray passes.");
        if button.clicked()
            && let Some((frame, key)) = ready
        {
            self.polarimeter = Some(Box::new(Panel::start(ui.ctx(), key, frame, art, self.flip)));
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
    }

    pub(in super::super) fn close_polarimeter(&mut self) {
        self.polarimeter = None;
    }
}

impl Bench {
    pub(in super::super) fn polarimeter(
        &mut self,
        ui: &mut Ui,
        h: f32,
        save: &mut ToolExport,
    ) -> bool {
        let Some(panel) = &mut self.preview.polarimeter else {
            return false;
        };
        ui.set_max_height(h.max(1.));
        let Some(action) = panel.show(ui, save) else {
            return true;
        };
        self.preview.close_polarimeter();
        match action {
            Action::Back => {}
            Action::Trace(query) => self.preview.inspection = Some(Inspection::new(query)),
            Action::Transfer(image, true) => self.map_to_relay(image),
            Action::Transfer(image, false) => self.adopt_source(image),
        }
        ui.ctx().request_repaint();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Kind, Part, capture::solve::Pixel, drag_between};
    use super::*;
    use clip_optics::archive::Origin;
    use egui::{pos2, vec2};
    use egui_kittest::{Harness, kittest::Queryable};
    use std::time::{Duration, Instant};

    #[derive(Default)]
    struct Rig {
        bench: Bench,
        save: ToolExport,
    }

    impl Rig {
        fn run(&mut self, ui: &mut Ui) {
            let b = &mut self.bench;
            if b.polarimeter(ui, ui.available_height(), &mut self.save) {
                return;
            }
            if b.capture.source().is_none() {
                b.project.imaging.active = true;
                b.project.rgb = false;
                b.project.nm = 550.;
                b.project.imaging.rays = 8;
                b.project.scene[0].half = 0.7;
                b.project.scene[2].half = 0.7;
                let mut retarder = Part::new(Kind::Retarder, 55.);
                retarder.light.axis = 0.;
                retarder.half = 40.;
                b.project.scene.insert(1, retarder);
                let pixel = Pixel {
                    i: [1.; 3],
                    u: [1.; 3],
                    ..Pixel::default()
                };
                let map = Map::new([9, 7], vec![pixel; 63], Origin::MeasuredLinear);
                b.adopt_source(ResultImage::from_map(ui.ctx(), map, None));
                b.preview.flip = true;
            }
            let art = b.capture.source().unwrap();
            b.preview.show(
                ui,
                &b.project,
                art,
                None,
                ui.available_height(),
                &mut self.save,
            );
        }
    }

    fn wait(h: &mut Harness<'_, Rig>, ready: impl Fn(&Preview) -> bool) {
        let start = Instant::now();
        while !ready(&h.state().bench.preview) {
            let p = &h.state().bench.preview;
            assert!(p.error.is_none(), "{:?}", p.error);
            let err = p.polarimeter.as_ref().and_then(|p| p.scan.error.as_ref());
            assert!(err.is_none(), "{err:?}");
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(6));
            h.step();
        }
        h.run_steps(2);
    }

    #[test]
    fn an_interactive_plate_traces_a_flipped_pixel_and_transfers_calibration_to_fourier_optics() {
        let mut h = Harness::builder()
            .with_size(vec2(1140., 770.))
            .build_ui_state(|ui, r: &mut Rig| r.run(ui), Rig::default());
        wait(&mut h, |p| p.ready_frame().is_some());
        let open = |h: &mut Harness<'_, Rig>| {
            h.get_by_label("Stokes plate…").click();
            wait(h, |p| {
                p.polarimeter
                    .as_ref()
                    .is_some_and(|panel| panel.image.is_some())
            });
        };
        open(&mut h);
        h.get_by_label("Circular").click();
        h.run_steps(3);
        let at = pos2(561., 580.);
        drag_between(&mut h, at, at);
        h.run_steps(3);
        let panel = h.state().bench.preview.polarimeter.as_ref().unwrap();
        let query = panel
            .image
            .as_ref()
            .unwrap()
            .viewer
            .selection(true)
            .unwrap();
        assert!(query.y < 3);
        h.get_by_label("Trace pixel").click();
        h.run_steps(2);
        let p = &h.state().bench.preview;
        assert!(p.polarimeter.is_none(), "Trace action was not received");
        assert_eq!(p.inspection.as_ref().unwrap().query, query);
        wait(&mut h, |p| p.detector_path().is_some());
        open(&mut h);
        h.get_by_label("Send to 4f").click();
        h.run_steps(2);
        let b = &h.state().bench;
        assert!(b.project.wave.active);
        assert!((b.project.wave.width_mm - 1.8).abs() < 1e-9);
        let map = b.capture.source().unwrap().map.unwrap();
        assert_eq!(map.simulation.unwrap().source, Some(Origin::MeasuredLinear));
        assert!(map.pixels[31].v[1] > 0.1);
        assert_eq!(b.project.nm, 550.);
    }

    #[test]
    fn rectangular_pixels_transfer_using_area_weighted_stokes_and_square_spacing() {
        let pixels = (0..16)
            .map(|k| Pixel {
                i: [k as f32; 3],
                v: [-(k as f32); 3],
                ..Pixel::default()
            })
            .collect();
        let map = Map::new([4, 4], pixels, Origin::Generated);
        let rectified = square_pixels(&map, [0.002, 0.004], &false.into()).unwrap();
        assert_eq!(rectified.size, [2, 4]);
        assert_eq!(rectified.pitch_mm, Some(0.004));
        assert_eq!(rectified.pixels[0].i, [0.5; 3]);
        assert_eq!(rectified.pixels[7].v, [-14.5; 3]);
        assert!(square_pixels(&map, [0.004, 0.002], &true.into()).is_err());
    }
}
