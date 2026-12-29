//! A query belongs to the settled plate. Changing the scene, crop, source
//! or output resolution drops its task along with the previous coordinates.
use super::super::{
    V,
    detector::{self, Path, Query, Report},
    fresnel,
    lens::Vec3,
    plate, polarization,
    polarization::xyz,
};
use super::*;
use egui::{Painter, Pos2};

pub(super) struct Inspection {
    pub query: Query,
    task: Option<AsyncSlot<Arc<Progress>, Option<Report>>>,
    report: Option<Report>,
    error: Option<String>,
    choice: usize,
    step: usize,
    port: polarization::Port,
    reveal: bool,
}

impl Inspection {
    pub fn new(query: Query) -> Self {
        Self {
            query,
            task: None,
            report: None,
            error: None,
            choice: 0,
            step: 0,
            port: Default::default(),
            reveal: true,
        }
    }

    fn start(&mut self, ctx: &egui::Context, key: &Key, art: &Source<'_>, frame: &Frame) {
        let cache = frame.cache.clone();
        let samples = frame.samples;
        let map = art.map.cloned();
        let depth = frame.depth.clone();
        let ctx = ctx.clone();
        let scene = key.scene.clone();
        let (query, quality, settings, single) = (self.query, key.target, key.imaging, key.single);
        let progress = Arc::new(Progress::default());
        let status = progress.clone();
        let task = Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
            let input = cache.input(map.as_deref(), depth.as_deref());
            let request = detector::Request {
                scene: &scene,
                input,
                quality,
                single,
                cancel,
                progress: &status,
                query,
            };
            let result = if settings.active {
                imaging::readout(request, &settings)
            } else {
                plate::readout(request, samples)
            };
            ctx.request_repaint();
            result
        });
        self.task = Some(AsyncSlot::new(progress, task));
    }

    pub fn poll(&mut self, ctx: &egui::Context, key: &Key, art: &Source<'_>, frame: &Frame) {
        if let Some((_, result)) = AsyncSlot::take_ready(&mut self.task) {
            match result {
                Ok(Some(report)) => self.report = Some(report),
                Ok(None) => {
                    self.error = Some("The selected photosite could not be traced.".to_owned())
                }
                Err(e) => self.error = Some(e.to_string()),
            }
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
        if self.report.is_none() && self.error.is_none() {
            if self.task.is_none() {
                self.start(ctx, key, art, frame);
            }
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    pub fn selected(&self) -> Option<(&Path, usize)> {
        let path = &self.report.as_ref()?.paths.get(self.choice)?.1;
        Some((path, path.legs.len().checked_sub(1 + self.step)?))
    }

    pub fn panel(&mut self, ui: &mut Ui, scene: &[Part]) -> bool {
        let mut close = false;
        let mut q = self.query;
        let header = ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Plate ({}, {})", q.x, q.y));
            for (i, c) in ["R", "G", "B"].iter().enumerate() {
                ui.selectable_value(&mut q.channel, i, *c);
            }
            close = ui.small_button("Close trace").clicked();
        });
        if std::mem::take(&mut self.reveal) {
            header.response.scroll_to_me(Some(egui::Align::Min));
        }
        if q != self.query {
            *self = Self::new(q);
            ui.ctx().request_repaint();
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        } else if let Some(report) = &self.report {
            report.controls(ui, scene, &mut self.choice, &mut self.step, &mut self.port);
        } else if let Some(task) = &self.task {
            let (stage, done, total) = task.key.read();
            if total > 0 {
                ui.add(
                    egui::ProgressBar::new((done as f32 / total as f32).min(1.))
                        .text(format!("{stage} · {done}/{total}")),
                );
            } else {
                ui.weak("Locating optical paths…");
            }
        }
        ui.separator();
        close
    }
}

impl Report {
    fn controls(
        &self,
        ui: &mut Ui,
        scene: &[Part],
        choice: &mut usize,
        step: &mut usize,
        port: &mut polarization::Port,
    ) {
        for note in &self.notes {
            ui.weak(*note);
        }
        if self.paths.is_empty() {
            ui.label("No direct or reflected light reached this channel.");
            return;
        }
        ui.label(format!(
            "Linear signal {:.5} · {} contributions",
            self.signal, self.count
        ));
        let old = *choice;
        egui::ComboBox::from_id_salt("detector-path")
            .width((ui.available_width() - 12.).min(275.))
            .selected_text(format!(
                "Path {} of {} strongest",
                1 + *choice,
                self.paths.len()
            ))
            .show_ui(ui, |ui| {
                for (i, (power, path)) in self.paths.iter().enumerate() {
                    let ghost = if path.ghost { " · ghost" } else { "" };
                    ui.selectable_value(
                        choice,
                        i,
                        format!(
                            "{} · {:.1} nm · {power:.3e} · #{}{ghost}",
                            i + 1,
                            path.nm,
                            path.source + 1
                        ),
                    );
                }
            });
        if old != *choice {
            *step = 0;
        }
        let (power, path) = &self.paths[*choice];
        ui.label(format!("{:.1} nm · {power:.4e} · Source {}",path.nm,path.source+1))
            .on_hover_text("The contribution includes source sampling, filters, plate gain and interpolation. Endpoint values at glass include propagation loss along the leg.");
        if let Some(v) = path.pupil {
            ui.weak(format!("Pupil sample ({:+.3}, {:+.3})", v.x, v.y))
                .on_hover_text("Unit-disk pupil sample before aperture shaping");
            if let Some(r) = path.residual_px {
                let t = format!("Grid interpolation error {r:.3} px");
                if r > 0.5 {
                    ui.colored_label(ui.visuals().warn_fg_color, t);
                } else {
                    ui.weak(t);
                }
            } else {
                ui.weak("The image grid interpolates light here. An exact ray from this source sample does not reach the plate.");
            }
        }
        if !path.legs.is_empty() {
            path.controls(ui, scene, step, port);
        }
    }
}

impl Path {
    fn controls(
        &self,
        ui: &mut Ui,
        scene: &[Part],
        step: &mut usize,
        port: &mut polarization::Port,
    ) {
        let last = self.legs.len() - 1;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(*step < last, egui::Button::new("Toward source"))
                .clicked()
            {
                *step += 1;
            }
            if ui
                .add_enabled(*step > 0, egui::Button::new("Toward plate"))
                .clicked()
            {
                *step -= 1;
            }
        });
        if last > 1 {
            ui.add(egui::Slider::new(step, 0..=last).text("Back steps"));
        }
        let i = last - *step;
        let leg = &self.legs[i];
        let name = |n: usize| format!("{} {}", n + 1, scene[n].name());
        let endpoint = |l: &detector::Leg| {
            let Some(n) = l.part else {
                return "GRIN step".to_owned();
            };
            match l.interface.as_ref().and_then(|event| event.face) {
                Some(face) => format!("{} · face {}", name(n), face + 1),
                None => name(n),
            }
        };
        let start = match self.legs[..i].last() {
            Some(l) => endpoint(l),
            None => name(self.source),
        };
        ui.strong(format!("{start} ← {}", endpoint(leg)));
        if self.pupil.is_some() {
            self.top_view(ui, i);
        }
        ui.monospace(format!("From {}\n  to {} mm", xyz(leg.start), xyz(leg.end)));
        let opl: f64 = self.legs[..i].iter().map(|l| l.opl_mm).sum();
        let end = opl + leg.opl_mm;
        let phase = (end * 1e6 / self.nm).rem_euclid(1.) * std::f64::consts::TAU;
        ui.label(format!("OPL {opl:.5} → {end:.5} mm"));
        ui.weak(format!("Propagation to endpoint · {phase:.3} rad mod 2π"))
            .on_hover_text("Path integral only. Global source, coating and thin-lens phases are not part of a geometric Stokes ray.");
        let start_state = |ui: &mut Ui| {
            let s = fresnel::reference(leg.direction);
            let p = leg.direction.cross(&s);
            ui.monospace(format!("S {}\nP {}", xyz(s), xyz(p)));
            polarization::state(ui, leg.light);
            polarization::graphics(ui, leg.light, None);
        };
        let title = "Light at start · forward frame";
        if let Some(event) = &leg.interface {
            ui.collapsing(title, start_state);
            let reflected = self
                .legs
                .get(i + 1)
                .and_then(|next| event.recorded_reflection(next));
            event.readout(ui, port, reflected);
        } else {
            ui.strong(title);
            start_state(ui);
        }
    }

    fn top_view(&self, ui: &mut Ui, i: usize) {
        ui.weak("X–Z view · normalized to each axis");
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.), Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4., view::plot_bg(ui));
        let mut lo = self.legs[0].start.xz();
        let mut hi = lo;
        for leg in &self.legs {
            lo = lo.inf(&leg.end.xz());
            hi = hi.sup(&leg.end.xz());
        }
        let size = (hi - lo).sup(&V::repeat(1e-5));
        let scale = (rect.size() - vec2(18., 18.)) / vec2(size.x as f32, size.y as f32);
        let map = |v: Vec3| {
            let d = v.xz() - (lo + hi) * 0.5;
            rect.center() + vec2(d.x as f32, d.y as f32) * scale
        };
        self.paint(&painter, map, i, crate::tools::science::accent(ui));
    }

    pub(in super::super) fn paint(
        &self,
        p: &Painter,
        map: impl Fn(Vec3) -> Pos2,
        i: usize,
        color: Color32,
    ) {
        for leg in &self.legs {
            let span = [map(leg.start), map(leg.end)];
            p.line_segment(span, (3.5, Color32::BLACK));
            p.line_segment(span, (1.7, Color32::WHITE));
        }
        let (a, b) = (map(self.legs[i].start), map(self.legs[i].end));
        p.line_segment([a, b], (3.5, color));
        let len = a.distance(b);
        if len > 15. {
            p.arrow(
                a.lerp(b, 0.72),
                (a - b) * (0.5_f32.min(44. / len)),
                (3., color),
            );
        }
        for pos in [a, b] {
            p.circle(pos, 4., color, (1.5, Color32::BLACK));
        }
    }
}

impl Preview {
    pub fn has_trace(&self) -> bool {
        self.inspection.is_some()
    }

    pub fn detector_panel(&mut self, ui: &mut Ui) -> bool {
        let (Some(inspection), Some(key)) = (&mut self.inspection, &self.key) else {
            return false;
        };
        if inspection.panel(ui, &key.scene) {
            self.inspection = None;
        }
        true
    }

    pub fn detector_path(&self) -> Option<(&Path, usize)> {
        self.inspection.as_ref()?.selected()
    }

    pub fn unpin_detector(&mut self) {
        self.inspection = None;
    }

    pub(super) fn inspect_pixel(&mut self, response: &egui::Response) {
        if response.clicked() && response.ctx.input(|i| i.modifiers.shift) {
            self.inspection = None;
            response.ctx.request_repaint_of(egui::ViewportId::ROOT);
            return;
        }
        let Some((x, y, [r, g, b])) = self.hover_pixel else {
            return;
        };
        let Some(frame) = self.ready_frame() else {
            response
                .clone()
                .on_hover_text("Path inspection is available when rendering finishes.");
            return;
        };
        // New readout text in a wrapping toolbar would move the image
        // between pointer-down and pointer-up at some window widths.
        response.clone().on_hover_ui_at_pointer(|ui| {
            let [red, green, blue] = frame.linear[(x, y)].0;
            ui.strong(format!("Plate ({x}, {y})"));
            ui.monospace(format!("Linear RGB   {red:.6}  {green:.6}  {blue:.6}"));
            ui.monospace(format!("Display RGB  {r}  {g}  {b}"));
            ui.weak("Click to trace this pixel");
        });
        if response.clicked() && !response.double_clicked() {
            let channel = self.inspection.as_ref().map_or(1, |p| p.query.channel);
            self.inspection = Some(Inspection::new(Query { x, y, channel }));
            response.ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
    }

    pub(super) fn markers(
        &self,
        p: &Painter,
        source: Option<(Rect, Rect)>,
        plate: Option<(Rect, Rect)>,
    ) {
        let (Some(inspection), Some(frame)) = (&self.inspection, self.ready_frame()) else {
            return;
        };
        let mark = |(image, clip): (Rect, Rect), x: f32, y: f32| {
            let at = image.min + image.size() * vec2(x, y);
            let p = p.with_clip_rect(clip.intersect(image));
            p.circle_stroke(at, 7., (3.5, Color32::BLACK));
            p.circle_stroke(at, 7., (1.8, Color32::YELLOW));
            p.circle_filled(at, 1.5, Color32::WHITE);
        };
        if let Some(rect) = plate {
            let (w, h) = frame.pixels.dimensions();
            let x = (inspection.query.x as f32 + 0.5) / w as f32;
            let y = (inspection.query.y as f32 + 0.5) / h as f32;
            mark(rect, x, if self.flip { 1. - y } else { y });
        }
        if let Some(rect) = source
            && let Some(uv) = self.detector_path().and_then(|(path, _)| path.uv)
        {
            mark(rect, uv.x as f32, uv.y as f32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::art::ToolExport;
    use egui_kittest::{Harness, kittest::Queryable};

    struct Rig {
        preview: Preview,
        project: Project,
        save: ToolExport,
        image: Arc<RgbaImage>,
        original: Option<TextureHandle>,
        target: Pos2,
    }

    impl Rig {
        fn show(&mut self, ui: &mut Ui) {
            let image = &self.image;
            let original = self.original.get_or_insert_with(|| {
                ui.ctx().load_texture(
                    "test source",
                    display_image(ui.ctx(), image),
                    TextureOptions::LINEAR,
                )
            });
            let art = Source {
                original,
                small: image,
                exposure: None,
                full: image,
                map: None,
                small_map: None,
                angular: None,
            };
            let top = ui.cursor().top();
            let left = ui.cursor().left();
            let w = ui.available_width();
            self.preview
                .show(ui, &self.project, art, None, 300., &mut self.save);
            self.target = egui::pos2(left + w * 0.75, top + 230.);
            self.preview.detector_panel(ui);
        }
    }

    fn wait(h: &mut Harness<'_, Rig>, ready: impl Fn(&Preview) -> bool) {
        let start = Instant::now();
        while !ready(&h.state().preview) {
            assert!(
                start.elapsed() < Duration::from_secs(12),
                "detector job failed or stalled"
            );
            std::thread::sleep(Duration::from_millis(4));
            h.step();
        }
    }

    #[cfg(feature = "optics-screenshots")]
    #[test]
    #[ignore = "requires a headless wgpu adapter and a screenshot destination"]
    fn render_rain_convergence() {
        use super::super::super::presets;
        let mut project = presets::make(presets::IMAGE_FX, 0);
        // Isolate the light cast by the grating against a black field.
        project.scene[0].light.power = 0.;
        let mut preview = Preview::default();
        preview.options.diagnose = true;
        let state = Rig {
            preview,
            project,
            save: Default::default(),
            image: Arc::new(RgbaImage::from_pixel(384, 256, image::Rgba([0, 0, 0, 255]))),
            original: None,
            target: Pos2::ZERO,
        };
        let mut h = Harness::builder()
            .with_size(vec2(1040., 630.))
            .with_render_cursor(false)
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .build_ui_state(|ui, s: &mut Rig| s.show(ui), state);
        let dir = std::path::PathBuf::from(std::env::var_os("LSC_OPTICS_SCREENSHOTS").unwrap());
        std::fs::create_dir_all(&dir).unwrap();
        let start = Instant::now();
        h.run_steps(3);
        let mut draft = None;
        while h.state().preview.ready_frame().is_none() {
            assert!(start.elapsed() < Duration::from_secs(180));
            std::thread::sleep(Duration::from_millis(16));
            h.step();
            let v = &h.state().preview;
            if v.task
                .as_ref()
                .is_some_and(|t| t.key.stage == Stage::Target)
            {
                draft = v.last.as_ref().map(|f| f.pixels.clone());
            }
        }
        draft.unwrap().save(dir.join("rain-coarse.png")).unwrap();
        let frame = h.state().preview.ready_frame().unwrap();
        frame.pixels.save(dir.join("rain-refined.png")).unwrap();
        assert!(frame.delta.as_ref().unwrap().percent > 0.);
        h.get_by_label("Sampling · High").click();
        h.run_steps(4);
        h.render()
            .unwrap()
            .save(dir.join("rain-sampling.png"))
            .unwrap();
    }

    #[test]
    fn sampling_menu_refines_the_requested_size_and_excludes_overlay_from_output() {
        let mut project = Project::default();
        project.rgb = false;
        let state = Rig {
            preview: Preview::default(),
            project,
            save: Default::default(),
            image: Arc::new(RgbaImage::from_pixel(
                33,
                33,
                image::Rgba([100, 125, 80, 255]),
            )),
            original: None,
            target: Pos2::ZERO,
        };
        let mut h = Harness::builder()
            .with_size(vec2(1060., 820.))
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .build_ui_state(|ui, s: &mut Rig| s.show(ui), state);
        wait(&mut h, |p| p.ready_frame().is_some());
        let original = h.state().preview.ready_frame().unwrap().pixels.clone();
        h.get_by_label("Sampling · High").click();
        h.run_steps(3);
        h.get_by_label("Convergence overlay").click();
        h.run_steps(3);
        wait(&mut h, |p| {
            p.ready_frame().is_some_and(|f| f.delta.is_some())
        });
        let frame = h.state().preview.ready_frame().unwrap();
        assert_eq!(frame.pixels, original);
        assert_eq!(frame.delta.as_ref().unwrap().texture.resolution(), [33, 33]);
    }

    #[test]
    fn flipped_plate_click_traces_to_source_switches_channel_and_expires_on_edit() {
        let mut p = Project::default();
        p.rgb = false;
        p.imaging.active = true;
        p.imaging.rays = 8;
        let state = Rig {
            preview: Preview {
                flip: true,
                ..Default::default()
            },
            project: p,
            save: Default::default(),
            image: Arc::new(RgbaImage::from_pixel(
                24,
                24,
                image::Rgba([215, 140, 100, 255]),
            )),
            original: None,
            target: Pos2::ZERO,
        };
        let mut h = Harness::builder()
            .with_size(vec2(840., 1040.))
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .build_ui_state(|ui, s: &mut Rig| s.show(ui), state);
        wait(&mut h, |p| p.ready_frame().is_some());
        let target = h.state().target;
        h.hover_at(target);
        h.step();
        let (x, y, _) = h.state().preview.hover_pixel.expect("target inside plate");
        assert!(y < 12);
        h.drag_at(target);
        h.step();
        h.event(egui::Event::PointerButton {
            pos: target,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        h.step();
        assert_eq!(
            h.state().preview.inspection.as_ref().unwrap().query,
            Query { x, y, channel: 1 }
        );
        wait(&mut h, |p| p.detector_path().is_some());
        h.run_steps(2);
        let (a, i) = h.state().preview.detector_path().unwrap();
        assert!(a.uv.unwrap().y > 0.5);
        assert_eq!(i, a.legs.len() - 1);
        h.get_by_label("Toward source").click();
        h.run_steps(2);
        assert_eq!(h.state().preview.detector_path().unwrap().1, i - 1);
        h.get_by_label("R").click();
        h.run_steps(2);
        wait(&mut h, |p| p.detector_path().is_some());
        let inspection = h.state().preview.inspection.as_ref().unwrap();
        assert_eq!(inspection.query.channel, 0);
        assert_eq!(inspection.step, 0);
        h.state_mut().project.scene[1].focal += 1.;
        h.step();
        assert!(h.state().preview.inspection.is_none());
    }

    #[test]
    fn refine_2x_doubles_samples_and_keep_refining_stops_cleanly() {
        let mut p = Project::default();
        p.rgb = false;
        p.imaging.active = true;
        p.imaging.rays = 16;
        p.scene[2].pos.x -= 20.;
        let state = Rig {
            preview: Preview::default(),
            project: p,
            save: Default::default(),
            image: Arc::new(RgbaImage::from_fn(24, 24, |x, y| {
                image::Rgba([(x * 10) as u8, (y * 10) as u8, 128, 255])
            })),
            original: None,
            target: Pos2::ZERO,
        };
        let mut h = Harness::builder()
            .with_size(vec2(1060., 820.))
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .build_ui_state(|ui, s: &mut Rig| s.show(ui), state);
        wait(&mut h, |p| p.ready_frame().is_some());
        let initial_samples = h.state().preview.ready_frame().unwrap().samples;
        assert!(initial_samples >= 16);

        h.get_by_label("Refine 2×").click();
        wait(&mut h, |p| {
            p.task
                .as_ref()
                .is_some_and(|job| job.key.stage == Stage::Refine)
        });
        let preview = &mut h.state_mut().preview;
        assert!(
            preview.accumulation.is_none(),
            "the worker owns the buffers"
        );
        preview.options.denoise = true;
        h.step();
        assert!(h.state().preview.ready_frame().is_none());
        wait(&mut h, |p| p.ready_frame().is_some());
        let frame = h.state().preview.ready_frame().unwrap();
        assert!(
            frame.options.denoise,
            "completed export uses the latest processing"
        );
        let doubled = frame.samples;
        assert_eq!(doubled, initial_samples * 2);

        h.get_by_label("Keep refining").click();
        h.run_steps(2);
        let deadline = Instant::now() + Duration::from_secs(12);
        while h
            .state()
            .preview
            .last
            .as_ref()
            .is_none_or(|f| f.samples <= doubled)
        {
            assert!(Instant::now() < deadline, "Keep refining did not advance");
            std::thread::sleep(Duration::from_millis(6));
            h.step();
        }
        assert!(h.state().preview.grinding);
        h.get_by_label("Keep refining").click();
        h.run_steps(2);
        wait(&mut h, |p| p.ready_frame().is_some());
        assert!(!h.state().preview.grinding);
    }
}
