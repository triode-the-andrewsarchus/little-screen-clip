use super::*;
use clip_file_formats::inspection::paging::{Frames, Location, Navigation};
use little_clip_core::{BackgroundJobs, jobs::task::Task};
use std::{sync::LazyLock, time::Duration};
static JOBS: LazyLock<BackgroundJobs> = LazyLock::new(|| BackgroundJobs::new(2, 6));

#[derive(Default)]
pub(super) struct Reader {
    requested: Location,
    layer_target: Option<usize>,
    current: Option<Box<Report>>,
    task: Option<Task<Result<Report, String>>>,
    error: Option<String>,
    transport: clip_ui::animation::Transport,
    texture: Option<(usize, egui::TextureHandle)>,
    zoom: f32,
}
impl Reader {
    fn request(&mut self, nav: &Navigation, at: Location) {
        self.error = None;
        self.requested = at;
        let source = nav.clone();
        self.task = Some(Task::start(&JOBS, Duration::from_secs(16), move |cancel| {
            source.request(at, cancel)
        }));
    }
    fn poll(&mut self, ui: &mut Ui, inspector: &mut Inspector) {
        let Some(task) = &self.task else { return };
        ui.ctx().request_repaint_after(Duration::from_millis(32));
        if let Some(result) = task.poll() {
            self.task = None;
            if self
                .layer_target
                .is_some_and(|page| page != self.requested.page)
            {
                // Drag moved again. Retain the last displayed mask while the
                // next frame requests the newest position.
                return;
            }
            match result.map_err(|e| e.to_string()).and_then(|r| r) {
                Err(e) => self.error = Some(e),
                Ok(report) => {
                    self.current = Some(Box::new(report));
                    self.texture = None;
                    inspector.query.clear();
                    inspector.matches.clear();
                    inspector.selected = 0;
                }
            }
        }
    }
    pub(super) fn show(
        &mut self,
        inspector: &mut Inspector,
        ui: &mut Ui,
        original: &Report,
        c: WorkbenchColors,
    ) {
        self.poll(ui, inspector);
        let current = self.current.take();
        let report = current.as_deref().unwrap_or(original);
        let nav = report.navigation.as_ref().expect("paged report");
        if nav.is_resin() {
            self.resin(ui, report, nav, c);
            self.current = current;
            return;
        }
        let mut at = nav.at;
        let is_table = matches!(report.visual, Visual::Table(_));
        ui.add_enabled_ui(self.task.is_none(), |ui| {
            navigation(ui, nav, &mut at, report)
        });
        self.progress(ui, c);
        match &report.visual {
            Visual::Table(rows) => {
                inspector.controls(ui, report, c);
                inspector.table(ui, report, rows, ui.available_height() * 0.63);
                inspector.records(ui, report);
            }
            Visual::Frames(f) => {
                if let Some(frame) = self.frames(ui, f) {
                    at.page = frame;
                }
            }
            _ => {}
        }
        if at.section != nav.at.section {
            at = Location {
                section: at.section,
                ..Default::default()
            };
            self.transport.frame = 0;
        }
        let initial = !is_table && current.is_none() && self.error.is_none();
        if self.task.is_none()
            && (initial || at != nav.at && (self.error.is_none() || self.requested != at))
        {
            self.request(nav, at);
            ui.ctx().request_repaint();
        }
        if self.error.is_some() && ui.button("Retry").clicked() {
            self.request(nav, self.requested);
        }
        self.current = current;
    }
    fn resin(&mut self, ui: &mut Ui, report: &Report, nav: &Navigation, c: WorkbenchColors) {
        let Visual::Frames(frame) = &report.visual else {
            return;
        };
        let count = frame.pages - 1;
        let mut next = self.layer_target.unwrap_or(nav.at.page);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut next, 0, "Overview");
            if ui.add_enabled(next > 1, egui::Button::new("◀")).clicked() {
                next -= 1;
            }
            let mut layer = next.max(1);
            let slider = ui.add(egui::Slider::new(&mut layer, 1..=count).text("Layer"));
            if slider.clicked() || slider.changed() {
                next = layer;
            }
            if ui
                .add_enabled(next < count, egui::Button::new("▶"))
                .clicked()
            {
                next += 1;
            }
            ui.menu_button("Print settings", |ui| {
                for row in &report.rows {
                    ui.label(format!("{}   {}", row.name, row.value));
                }
            });
        });
        if self.layer_target != Some(next) {
            self.error = None;
            self.layer_target = Some(next);
        }
        // Let the pending read finish and skip intermediate drag positions.
        if self.task.is_none() && next != nav.at.page && self.error.is_none() {
            self.request(
                nav,
                Location {
                    page: next,
                    ..nav.at
                },
            );
        }
        self.progress(ui, c);
        if self.error.is_some() && ui.button("Retry").clicked() {
            self.request(nav, self.requested);
        }
        ui.label(&report.summary);
        self.frames(ui, frame);
    }
    fn progress(&mut self, ui: &mut Ui, c: WorkbenchColors) {
        if self.task.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                if ui.button("Cancel").clicked() {
                    self.task = None;
                    self.error = Some("Cancelled".into());
                }
            });
        }
        if let Some(error) = &self.error {
            ui.colored_label(c.warning, error);
        }
    }
    fn frames(&mut self, ui: &mut Ui, f: &Frames) -> Option<usize> {
        let frame = if f.fps > 0. {
            if self.task.is_some() {
                let playing = self.transport.playing;
                self.transport.playing = false;
                let frame = self.transport.show(ui, f.total, f.fps);
                self.transport.playing = playing;
                frame
            } else {
                self.transport.show(ui, f.total, f.fps)
            }
        } else {
            0
        };
        let local = frame.saturating_sub(f.first).min(f.count - 1);
        if self.texture.as_ref().map(|t| t.0) != Some(local) {
            let image =
                egui::ColorImage::from_rgba_premultiplied([f.width, f.height], f.pixels(local));
            self.texture = Some((
                local,
                ui.ctx()
                    .load_texture("page", image, egui::TextureOptions::LINEAR),
            ));
        }
        self.zoom = self.zoom.max(1.);
        ui.add(egui::Slider::new(&mut self.zoom, 1.0..=6.).text("Zoom"));
        if let Some((_, texture)) = &self.texture {
            let size = texture.resolution_vec2();
            let area = ui.available_size().max(vec2(1., 1.));
            let fit = (area.x / size.x).min(area.y / size.y) * self.zoom;
            egui::ScrollArea::both().id_salt("document").show(ui, |ui| {
                ui.add(egui::Image::new(texture).fit_to_exact_size(size * fit));
            });
        }
        (!(f.first..f.first + f.count).contains(&frame)).then_some(frame)
    }
}

type Slot = std::sync::Arc<std::sync::OnceLock<egui::TextureHandle>>;
#[derive(Default)]
struct Frame;
impl egui::cache::ComputerMut<(u64, usize), Slot> for Frame {
    fn compute(&mut self, _: (u64, usize)) -> Slot {
        Slot::default()
    }
}
pub(super) fn strip(ui: &Ui, rect: Rect, frames: &Frames) {
    if frames.fps <= 0. {
        return;
    }
    let t = ui.input(|i| i.time);
    let idx = ((t * frames.fps as f64) as usize) % frames.count;
    // The frame cache drops textures once the row scrolls out of view.
    let slot = ui.memory_mut(|m| {
        m.caches
            .cache::<egui::cache::FrameCache<Slot, Frame>>()
            .get((frames.id, idx))
            .clone()
    });
    let tex = slot.get_or_init(|| {
        let image = egui::ColorImage::from_rgba_premultiplied(
            [frames.width, frames.height],
            frames.pixels(idx),
        );
        ui.ctx()
            .load_texture("animation", image, egui::TextureOptions::LINEAR)
    });
    let size = tex.resolution_vec2();
    let dst = Rect::from_center_size(
        rect.center(),
        size * (rect.width() / size.x).min(rect.height() / size.y),
    );
    ui.painter_at(rect).image(
        tex.id(),
        dst,
        Rect::from_min_max(egui::Pos2::ZERO, pos2(1., 1.)),
        Color32::WHITE,
    );
    ui.ctx()
        .request_repaint_after(Duration::from_secs_f32(1. / frames.fps.clamp(1., 30.)));
}
fn page_controls(ui: &mut Ui, nav: &Navigation, at: &mut Location, last: usize) {
    if ui
        .add_enabled(at.page > 0, egui::Button::new("Previous"))
        .clicked()
    {
        at.page -= 1;
    }
    let mut page = at.page + 1;
    if ui
        .add(
            egui::DragValue::new(&mut page)
                .prefix("Page ")
                .range(1..=last),
        )
        .changed()
    {
        at.page = page - 1;
    }
    if ui
        .add_enabled(nav.more, egui::Button::new("Next"))
        .clicked()
    {
        at.page += 1;
    }
    if nav.columns > 32 {
        if ui
            .add_enabled(at.column > 0, egui::Button::new("◀ Columns"))
            .clicked()
        {
            at.column -= 1;
        }
        ui.label(format!(
            "{}–{} of {}",
            at.column * 32 + 1,
            ((at.column + 1) * 32).min(nav.columns),
            nav.columns
        ));
        if ui
            .add_enabled(
                (at.column + 1) * 32 < nav.columns,
                egui::Button::new("Columns ▶"),
            )
            .clicked()
        {
            at.column += 1;
        }
    }
}

fn navigation(ui: &mut Ui, nav: &Navigation, at: &mut Location, report: &Report) {
    ui.horizontal_wrapped(|ui| {
        if !nav.sections.is_empty() {
            egui::ComboBox::from_id_salt("section")
                .selected_text(&nav.sections[at.section])
                .show_ui(ui, |ui| {
                    for (i, name) in nav.sections.iter().enumerate() {
                        ui.selectable_value(&mut at.section, i, name);
                    }
                });
        }
        let last = match &report.visual {
            Visual::Table(_) => Some(100_000_001),
            Visual::Frames(f) if f.fps == 0. => Some(f.pages),
            _ => None,
        };
        if let Some(last) = last {
            page_controls(ui, nav, at, last);
        }
        ui.weak(&report.summary);
    });
}

#[cfg(test)]
#[test]
fn resin_layer_scrubbing_coalesces_drag_targets_and_restores_the_overview() {
    let ctx = egui::Context::default();
    let mut reader = Reader::default();
    let mut inspector = Inspector::default();
    let colors = WorkbenchColors::from_palette(&AppPalette::default());
    let document = super::fixture("reef.pwma");
    let mut render = |reader: &mut Reader| {
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            reader.show(&mut inspector, ui, &document, colors);
        });
        assert!(output.shapes.iter().any(|shape| matches!(
            &shape.shape, egui::Shape::Text(t) if t.galley.text()=="Print settings"
        )));
        output.drop_without_applying_deltas();
    };
    render(&mut reader);
    assert!(reader.task.is_none());
    reader.layer_target = Some(1);
    render(&mut reader);
    assert!(reader.task.is_some());
    for target in [14, 0] {
        reader.layer_target = Some(target);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            render(&mut reader);
            assert!(reader.error.is_none(), "{:?}", reader.error);
            if reader.task.is_none() {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            reader
                .current
                .as_ref()
                .unwrap()
                .navigation
                .as_ref()
                .unwrap()
                .at
                .page,
            target
        );
    }
}
