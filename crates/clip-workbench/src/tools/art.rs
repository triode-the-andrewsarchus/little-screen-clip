//! On-demand desktop measurements. Keep only the results after closing an overlay.
mod displays;
mod extra;
mod guides;
mod input;
pub(super) use input::Input as ImageInput;
pub(super) use palette::artwork::Artwork as ImageArtwork;
pub(super) use palette::picker::oklch_picker;
pub(super) use palette::{artwork::Reference as ImageReference, files::Files as ToolExport};
mod measure;
mod overlay;
mod palette;
mod portal;
mod results;
mod wayland;

use crate::{AppPalette, BackgroundJobs, tools::file_input::Destination};
use clip_ui::buttons::ButtonRole;
use egui::{ColorImage, Context, Pos2, Ui, ViewportBuilder, ViewportId};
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
    guides: guides::Studio,
    studio: palette::Studio,
    source: Source,
    displays: displays::Selector,
    launch: bool,
    capture: Option<Task<Result<(ColorImage, Pos2), String>>>,
    active: Option<Active>,
    sampling: Option<Task<(Region, Sample)>>,
    measurements: results::Captures<Region>,
    colors: results::Captures<(Region, Sample)>,
    error: Option<String>,
}

const TOOLS: [Tool; 4] = [Tool::Ruler, Tool::Picker, Tool::Palette, Tool::Guides];
impl Art {
    pub(super) fn labels() -> Vec<&'static str> {
        [&TOOLS.map(Tool::title)[..], extra::TABS].concat()
    }
    pub(super) fn select(&mut self, i: usize) {
        self.suspend();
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
    pub(super) fn destination(&self) -> Option<Destination> {
        match self.tool {
            Tool::Palette if !self.studio.saving() => Some(Destination::Palette),
            Tool::Guides => Some(Destination::Composition),
            Tool::Extra(index) if extra::accepts_image(index) => {
                Some(Destination::ImageTool(index))
            }
            _ => None,
        }
    }
    pub(super) fn poll_studio(
        &mut self,
        ctx: &Context,
        owner: Option<Destination>,
        dropped: Option<std::path::PathBuf>,
        hovered: bool,
    ) {
        self.extra.poll(ctx);
        self.studio.hovering = hovered && owner == Some(Destination::Palette);
        let palette = match (owner, dropped) {
            (Some(Destination::Composition), Some(path)) => {
                self.guides.image.open(ctx, path);
                None
            }
            (Some(Destination::ImageTool(index)), Some(path)) => {
                self.extra.open_image(ctx, index, path);
                None
            }
            (Some(Destination::Palette), path) => path,
            _ => None,
        };
        self.studio.poll(ctx, palette);
    }
    pub(crate) fn dismiss_selector(&mut self) -> bool {
        self.displays.dismiss()
    }
    pub(super) fn suspend(&mut self) {
        self.extra.suspend();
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
        if image.resolution().into_iter().max().unwrap_or(0) > limit {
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
            .with_inner_size(image.source_size() / scale)
            .with_fullscreen(true);
        let image = Arc::new(image);
        let state = Arc::new(Mutex::new(Overlay::new(
            ctx,
            image.clone(),
            self.tool,
            self.guides.style,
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
                self.measurements.push(region);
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
    fn open_lab(&mut self, index: usize, color: egui::Color32, standalone: bool) {
        if standalone {
            let value = format!("{index}:{}", measure::hex(color));
            self.error = super::standalone::spawn("color-lab", Some(&value)).err();
        } else {
            self.extra.lab_color(index, color);
            self.select(TOOLS.len());
        }
    }
    pub(super) fn receive_color(&mut self, input: &str) {
        if let Some((slot, value)) = input.split_once(':')
            && let Ok(index @ 0..=1) = slot.parse::<usize>()
            && let Ok(color) = egui::Color32::from_hex(value)
        {
            self.extra.lab_color(index, color);
        }
    }
    pub(super) fn selected(&self) -> usize {
        match self.tool {
            Tool::Extra(i) => TOOLS.len() + i,
            tool => TOOLS.iter().position(|t| *t == tool).unwrap_or_default(),
        }
    }
    pub(super) fn tool_tabs(&mut self, ui: &mut Ui, palette: &AppPalette) {
        use crate::ui_tabs::{Tab, TabBar};
        let labels = Self::labels();
        let make_tabs = |compact: bool, narrow: bool| {
            labels
                .iter()
                .copied()
                .enumerate()
                .map(|(i, title)| {
                    let item = Self::item(i);
                    let label = match (compact, item) {
                        (true, Tool::Picker) => "Picker",
                        (true, Tool::Ruler) => "Ruler",
                        (true, Tool::Palette) => "Palette",
                        (_, Tool::Guides) if narrow => "Guides",
                        (_, Tool::Extra(1)) if narrow => "Vision",
                        (_, Tool::Extra(4)) if narrow => "Pixels",
                        (_, Tool::Extra(5)) if narrow => "Type",
                        _ => title,
                    };
                    Tab::new(item, title).short_label(label)
                })
                .collect::<Vec<_>>()
        };
        let tabs = [(false, false), (true, false)]
            .into_iter()
            .map(|(compact, narrow)| make_tabs(compact, narrow))
            .find(|tabs| Tab::row_fits(ui, tabs))
            .unwrap_or_else(|| make_tabs(true, true));
        if let Some(tool) = TabBar::new("art_tool", self.tool, &tabs, palette).show(ui) {
            self.suspend();
            self.tool = tool;
            self.error = None;
        }
    }
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        slots: Option<&crate::SlotManager>,
        standalone: bool,
    ) {
        ui.add_space(3.);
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
                "Overlay screen"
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
            if self.tool == Tool::Guides {
                ui.separator();
                self.guides.toolbar(ui, slots.and_then(|s| s.left_hand()));
            }
        });
        self.displays.show(ui, &mut self.source);
        ui.add_space(6.);
        if self.tool == Tool::Palette {
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            self.studio
                .show(ui, slots.and_then(|s| s.left_hand()), &self.colors.items);
            return;
        }
        if self.tool == Tool::Guides {
            if let Some(error) = &self.error {
                ui.label(error);
            }
            self.guides.preview(ui, &mut self.extra.export);
            return;
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        egui::ScrollArea::vertical()
            .id_salt(("art_results", self.tool.title()))
            .show(ui, |ui| match self.tool {
                Tool::Ruler => self.measurements.ruler(ui),
                Tool::Picker if self.sampling.is_some() => {
                    ui.spinner();
                }
                Tool::Picker => {
                    if let Some((index, color)) = self.colors.picker(ui) {
                        self.open_lab(index, color, standalone);
                    }
                }
                _ => {}
            });
    }
    fn poll(&mut self, ui: &Ui) {
        if let Some(result) = self.sampling.as_ref().and_then(Task::poll) {
            self.sampling = None;
            match result {
                Ok(sample) => {
                    self.colors.push(sample);
                }
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        if self.sampling.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(25));
        }
    }
}
