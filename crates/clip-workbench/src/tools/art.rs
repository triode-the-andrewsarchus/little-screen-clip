//! On-demand desktop measurements. Keep only the results after closing an overlay.
mod displays;
mod extra;
mod guides;
mod measure;
mod overlay;
mod palette;
mod portal;
mod wayland;

use crate::{AppPalette, BackgroundJobs};
use clip_ui::buttons::ButtonRole;
use egui::{Color32, ColorImage, Context, Pos2, Ui, ViewportBuilder, ViewportId, vec2};
use little_clip_core::{SessionKind, detect_session_kind, jobs::task::Task};
use measure::*;
use overlay::Overlay;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Clone, Copy, Default, PartialEq)]
enum Tool {
    #[default]
    Ruler,
    Picker,
    Palette,
    Guides,
    Extra(usize),
}
impl Tool {
    fn title(self) -> &'static str {
        match self {
            Self::Ruler => "Screen ruler",
            Self::Picker => "Color picker",
            Self::Palette => "Palette maker",
            Self::Guides => "Composition",
            Self::Extra(i) => extra::TABS[i],
        }
    }
}

#[derive(Default, Clone, PartialEq)]
enum Source {
    #[default]
    Auto,
    Output(String),
    Portal,
}
impl Source {
    fn name(&self) -> &str {
        match self {
            Self::Auto => "Automatic",
            Self::Portal => "Desktop portal",
            Self::Output(name) => name,
        }
    }
    fn capture(self, cancel: &AtomicBool, timeout: Duration) -> Result<(ColorImage, Pos2), String> {
        if detect_session_kind() == SessionKind::X11 {
            return crate::popup::x11::capture(
                match &self {
                    Self::Output(n) => Some(n),
                    _ => None,
                },
                false,
            );
        }
        crate::popup::while_hidden(timeout, || self.capture_wayland(cancel))
    }
    fn capture_wayland(self, cancel: &AtomicBool) -> Result<(ColorImage, Pos2), String> {
        // Wait for the workspace change or the transparent fallback frame.
        std::thread::sleep(Duration::from_millis(150));
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let image = match self {
            Self::Output(name) => wayland::capture(Some(&name)).map_err(|e| e.to_string())?,
            Self::Portal => portal::capture(cancel).map_err(|e| e.to_string())?,
            Self::Auto => wayland::capture(None).or_else(|direct| {
                portal::capture(cancel).map_err(|e| format!("{direct}. Desktop portal: {e}"))
            })?,
        };
        Ok((image, Pos2::ZERO))
    }
}

struct Active {
    image: Arc<ColorImage>,
    state: Arc<Mutex<Overlay>>,
    builder: ViewportBuilder,
}

#[derive(Default)]
pub(crate) struct Art {
    tool: Tool,
    extra: extra::State,
    guides: guides::Guides,
    pub(crate) studio: palette::Studio,
    source: Source,
    displays: displays::Selector,
    launch: bool,
    capture: Option<Task<Result<(ColorImage, Pos2), String>>>,
    active: Option<Active>,
    sampling: Option<Task<(Region, Sample)>>,
    measurements: Vec<Region>,
    colors: Vec<(Region, Sample)>,
    error: Option<String>,
}

const TOOLS: [Tool; 4] = [Tool::Ruler, Tool::Picker, Tool::Palette, Tool::Guides];
impl Art {
    pub(super) fn labels() -> Vec<&'static str> {
        [&TOOLS.map(Tool::title)[..], extra::TABS].concat()
    }
    pub(super) fn select(&mut self, i: usize) {
        self.displays = Default::default();
        self.error = None;
        self.tool = Self::item(i);
    }

    fn item(i: usize) -> Tool {
        TOOLS
            .get(i)
            .copied()
            .unwrap_or_else(|| Tool::Extra(i - TOOLS.len()))
    }
    pub(crate) fn saving(&self) -> bool {
        self.studio.saving() || self.extra.saving()
    }
    pub(crate) fn poll_studio(&mut self, ctx: &Context, visible: bool) {
        self.extra.poll(ctx);
        let accepts = match self.tool {
            Tool::Palette => !self.studio.saving(),
            Tool::Extra(index) => extra::accepts_image(index),
            _ => false,
        };
        let mut dropped = self
            .studio
            .dropped(ctx, visible && accepts && !self.capturing());
        if let Tool::Extra(index) = self.tool
            && let Some(path) = dropped.take()
        {
            self.extra.open_image(ctx, index, path);
        }
        self.studio.poll(ctx, dropped);
    }
    pub(crate) fn dismiss_selector(&mut self) -> bool {
        self.displays.dismiss()
    }
    pub(super) fn suspend(&mut self) {
        self.displays = Default::default();
    }
    pub(crate) fn capturing(&self) -> bool {
        self.launch || self.capture.is_some() || self.active.is_some()
    }
    pub(crate) fn overlay(&mut self, ctx: &Context) -> bool {
        if std::mem::take(&mut self.launch) {
            let source = self.source.clone();
            let timeout = Duration::from_secs(65);
            self.capture = Some(
                Task::start(BackgroundJobs::global(), timeout, move |cancel| {
                    source.capture(cancel, timeout)
                })
                .with_response_deadline(timeout),
            );
        }
        if let Some(task) = &self.capture {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.capture = None;
                ctx.request_repaint();
                return true;
            }
            let Some(result) = task.poll() else {
                ctx.request_repaint_after(Duration::from_millis(16));
                return true;
            };
            self.capture = None;
            match result.map_err(|e| e.to_string()).and_then(|r| r) {
                Ok((image, pos)) => self.open(ctx, image, pos),
                Err(e) => self.error = Some(e),
            }
        }
        if self.active.is_some() {
            self.run_overlay(ctx);
            return true;
        }
        false
    }
    fn open(&mut self, ctx: &Context, image: ColorImage, pos: Pos2) {
        let limit = ctx.input(|i| i.max_texture_side);
        if image.size.into_iter().max().unwrap_or(0) > limit {
            self.error = Some(format!(
                "This screen exceeds the GPU texture limit of {limit} px. Select one display."
            ));
            return;
        }
        let scale = ctx.pixels_per_point();
        let builder = ViewportBuilder::default()
            .with_title(self.tool.title())
            .with_app_id("little-clip-art")
            .with_decorations(false)
            .with_active(true)
            .with_always_on_top()
            .with_position(pos / scale)
            .with_inner_size(image.source_size / scale)
            .with_fullscreen(true);
        let image = Arc::new(image);
        let state = Arc::new(Mutex::new(Overlay::new(
            ctx,
            image.clone(),
            self.tool,
            self.guides,
        )));
        self.active = Some(Active {
            state,
            image,
            builder,
        });
    }
    fn run_overlay(&mut self, ctx: &Context) {
        let active = self.active.as_ref().unwrap();
        let state = active.state.clone();
        let result = state.lock().unwrap().result;
        let Some(selection) = result else {
            ctx.show_viewport_deferred(
                ViewportId::from_hash_of("desktop_art"),
                active.builder.clone(),
                move |ui, _| {
                    state.lock().unwrap().show(ui);
                },
            );
            return;
        };
        if let Some(region) = selection {
            if self.tool == Tool::Ruler {
                self.measurements.insert(0, region);
                self.measurements.truncate(12);
            } else if self.tool == Tool::Palette {
                let c = region.1.color(&active.image);
                self.studio.editor.assign([c.r(), c.g(), c.b()]);
            } else {
                let image = active.image.clone();
                self.sampling = Some(Task::start_unbounded(BackgroundJobs::global(), move |_| {
                    (region, Sample::calculate(&image, region))
                }));
            }
        }
        self.active = None;
        crate::popup::refocus_after_overlay();
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.request_repaint();
    }
    fn tool_tabs(&mut self, ui: &mut Ui, palette: &AppPalette) {
        use crate::ui_tabs::{Tab, TabBar};
        let compact = ui.available_width() < 1260.;
        let tabs = Self::labels()
            .into_iter()
            .enumerate()
            .map(|(i, title)| {
                let item = Self::item(i);
                let label = match (compact, item) {
                    (true, Tool::Picker) => "Picker",
                    (true, Tool::Ruler) => "Ruler",
                    (true, Tool::Palette) => "Palette",
                    _ => title,
                };
                Tab::new(item, label)
            })
            .collect::<Vec<_>>();
        if let Some(tool) = TabBar::new("art_tool", self.tool, &tabs, palette).show(ui) {
            self.displays = Default::default();
            self.tool = tool;
            self.error = None;
        }
    }
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        slots: Option<&crate::SlotManager>,
    ) {
        self.tool_tabs(ui, palette);
        ui.separator();
        self.poll(ui);
        if let Tool::Extra(i) = self.tool {
            self.extra.show(ui, i, slots);
            return;
        }
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            let enabled = if self.tool == Tool::Palette {
                self.studio.toolbar(ui);
                ui.separator();
                self.studio.editor.node_selected()
            } else {
                self.sampling.is_none()
            };
            let title = if self.tool == Tool::Guides {
                "Show guides"
            } else if self.tool == Tool::Ruler {
                "Measure screen"
            } else {
                "Pick from screen"
            };
            if ui
                .add_enabled(enabled, ButtonRole::Primary.button(title, palette))
                .clicked()
            {
                self.displays = Default::default();
                self.launch = true;
                self.error = None;
                ui.ctx().request_repaint();
            }
            self.displays.toggle(ui, &self.source);
        });
        self.displays.show(ui, &mut self.source);
        ui.add_space(6.);
        if self.tool == Tool::Palette {
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            self.studio
                .show(ui, slots.and_then(|s| s.left_hand()), &self.colors);
            return;
        }
        if self.tool == Tool::Guides {
            if let Some(error) = &self.error {
                ui.label(error);
            }
            self.guides.preview(ui);
            return;
        }
        ui.label(match self.tool {
            Tool::Ruler => "Drag to measure width, height and straight-line distance in pixels.",
            Tool::Palette | Tool::Guides | Tool::Extra(_) => return,
            Tool::Picker => {
                "Click a pixel or drag to find the average and most common colors in an area."
            }
        });
        ui.weak("Arrow keys move one pixel. Hold Shift for ten. Enter selects. Esc cancels.");
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        ui.add_space(12.);
        egui::ScrollArea::vertical()
            .id_salt("art_results")
            .show(ui, |ui| match self.tool {
                Tool::Ruler => measurement_history(ui, &mut self.measurements),
                Tool::Picker if self.sampling.is_some() => {
                    ui.spinner();
                }
                Tool::Palette | Tool::Guides | Tool::Extra(_) => {}
                Tool::Picker => color_history(ui, &mut self.colors),
            });
    }
    fn poll(&mut self, ui: &Ui) {
        if let Some(result) = self.sampling.as_ref().and_then(Task::poll) {
            self.sampling = None;
            match result {
                Ok(sample) => {
                    self.colors.insert(0, sample);
                    self.colors.truncate(12);
                }
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        if self.sampling.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(25));
        }
    }
}

fn copy(ui: &mut Ui, value: String) {
    if ui
        .button(egui::RichText::new(&value).monospace())
        .on_hover_text("Copy")
        .clicked()
    {
        ui.ctx().copy_text(value);
    }
}

fn measurement_history(ui: &mut Ui, measurements: &mut Vec<Region>) {
    let Some((&region, previous)) = measurements.split_first() else {
        return;
    };
    let clear = history_title(ui, region.describe());
    ruler_result(ui, region);
    if !previous.is_empty() {
        ui.add_space(12.);
        ui.separator();
        ui.strong("Previous measurements");
        for &r in previous {
            ui.horizontal_wrapped(|ui| {
                copy(ui, r.describe());
                let Region(Pixel(x, y), Pixel(u, v)) = r;
                ui.monospace(format!("{:.2} px   ({x}, {y}) → ({u}, {v})", r.distance()));
            });
        }
    }
    if clear {
        measurements.clear();
    }
}

fn history_title(ui: &mut Ui, title: String) -> bool {
    ui.horizontal(|ui| {
        ui.heading(title);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.button("Clear history").clicked()
        })
        .inner
    })
    .inner
}

fn color_history(ui: &mut Ui, colors: &mut Vec<(Region, Sample)>) {
    let Some((&(region, sample), previous)) = colors.split_first() else {
        return;
    };
    let clear = history_title(
        ui,
        if sample.count == 1 {
            format!("Pixel at ({}, {})", region.0.0, region.0.1)
        } else {
            region.describe()
        },
    );
    color_result(ui, sample);
    if !previous.is_empty() {
        ui.add_space(12.);
        ui.separator();
        ui.strong("Previous colors");
        for &(region, sample) in previous {
            ui.columns(2, |cols| {
                let pixel = sample.count == 1;
                for (ui, (name, color)) in cols.iter_mut().zip([
                    (if pixel { "Pixel" } else { "Average" }, sample.average),
                    ("Most common", sample.common),
                ]) {
                    ui.horizontal_wrapped(|ui| {
                        copy_swatch(
                            ui,
                            color,
                            vec2(44., 34.),
                            format!("{} · Copy hex", region.describe()),
                        );
                        ui.label(name);
                        color_codes(ui, color);
                    });
                    if pixel {
                        break;
                    }
                }
            });
        }
    }
    if clear {
        colors.clear();
    }
}

fn ruler_result(ui: &mut Ui, region: Region) {
    let Region(Pixel(x, y), Pixel(u, v)) = region;

    ui.weak(format!(
        "From ({x}, {y}) to ({u}, {v}) · dimensions include both endpoint pixels"
    ));
    ui.separator();
    let [w, h] = region.size();
    ui.columns(3, |cols| {
        for (ui, (label, value)) in cols.iter_mut().zip([
            ("Width", w.to_string()),
            ("Height", h.to_string()),
            ("Center distance", format!("{:.2}", region.distance())),
        ]) {
            ui.strong(label);
            ui.horizontal(|ui| {
                copy(ui, value);
                ui.label("px");
            });
        }
    });
}
fn color_result(ui: &mut Ui, s: Sample) {
    if s.count == 1 {
        swatch(ui, "Pixel", s.common);
        return;
    }
    ui.columns(2, |cols| {
        swatch(&mut cols[0], "Average", s.average);
        cols[0].weak("Mean of the red, green and blue channels");
        swatch(&mut cols[1], "Most common", s.common);
        cols[1].weak(format!(
            "{} of {} pixels · {:.2}%",
            s.frequency,
            s.count,
            100. * s.frequency as f64 / s.count as f64
        ));
    });
}
fn swatch(ui: &mut Ui, title: &str, color: Color32) {
    ui.strong(title);
    copy_swatch(
        ui,
        color,
        vec2(ui.available_width(), 112.),
        "Copy hex".into(),
    );
    ui.horizontal_wrapped(|ui| color_codes(ui, color));
}

fn copy_swatch(ui: &mut Ui, color: Color32, size: egui::Vec2, hint: String) {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    ui.painter().rect_filled(rect, 4., color);
    ui.painter().rect_stroke(
        rect,
        4.,
        ui.visuals().widgets.noninteractive.bg_stroke,
        egui::StrokeKind::Inside,
    );
    if response.on_hover_text(hint).clicked() {
        ui.ctx().copy_text(hex(color));
    }
}

fn color_codes(ui: &mut Ui, color: Color32) {
    copy(ui, hex(color));
    copy(
        ui,
        format!("rgb({}, {}, {})", color.r(), color.g(), color.b()),
    );
}
