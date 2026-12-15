use super::{
    CompanionLink, LARGE_SPICE_JOBS, SPICE_LAYOUT_SECONDS, ViewerState, eda_pan_zoom_canvas,
    retained::Drawing,
};
use crate::file_manager::read_job::{KeyedJob, RASTER_REPAINT, poll_current};
use crate::{file_manager::preview_job::Task, file_source::FileSource, shell::StudioPanelLayout};
use egui::{Color32, Rect, Stroke, Ui, Vec2};
use little_clip_core::jobs::task::AsyncSlot;
use little_clip_core::{
    BackgroundJobs,
    eda::{
        Document, EdaFormat, read_viewer_document,
        spice::{
            SpiceNetlistDocument,
            schematic::{DeviceLocation, generate},
        },
    },
};
use std::{
    sync::{Arc, LazyLock, atomic::AtomicBool},
    task::Poll,
    time::Duration,
};

static JOBS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(little_clip_core::jobs::Pool::Render, 2, 4));

#[derive(Clone, Copy, PartialEq, Eq)]
enum SheetKey {
    Saved,
    Generated(Option<usize>),
}

#[derive(Default)]
pub(super) struct View {
    scope: Option<usize>,
    pan: Vec2,
    zoom: f32,
    active: Option<(SheetKey, Result<Ready, String>)>,
    pending: KeyedJob<SheetKey, Ready>,
}

struct Ready {
    drawing: Drawing,
    devices: Vec<DeviceLocation>,
    omitted: Vec<(usize, String)>,
    missing_symbols: Vec<String>,
    drawing_limited: bool,
    external_definitions: usize,
    label_fallbacks: usize,
}

impl View {
    /// Returns true when the schematic owns the central workspace.
    pub(super) fn ui(
        &mut self,
        ui: &mut Ui,
        deck: &Arc<Document>,
        origin: &FileSource,
        related: &[CompanionLink],
        palette: &little_clip_core::palette::AppPalette,
        state: &mut ViewerState,
    ) -> bool {
        let Document::SpiceNetlist(net) = deck.as_ref() else {
            return false;
        };
        let saved = related
            .iter()
            .find(|link| link.format == EdaFormat::LtspiceSchematic);
        if saved.is_none() && self.scope.is_none() {
            self.scope = net.initial_schematic_scope();
        }
        let key = if saved.is_some() {
            SheetKey::Saved
        } else {
            SheetKey::Generated(self.scope)
        };
        self.controls(ui, net, key, &mut state.show_spice_source);
        if state.show_spice_source {
            self.pending = None;
            return false;
        }
        if saved.is_none()
            && let Some(reason) = net.no_circuit_reason()
        {
            ui.label(reason);
            return true;
        }
        self.update(ui.ctx(), key, origin, saved, deck);
        let show_initial = clip_ui::ui_ext::debounced_busy(
            ui.ctx(),
            ui.scope_id().with("spice-schematic-initial"),
            self.active.is_none(),
            clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        let Some((active_key, result)) = self.active.as_ref() else {
            if show_initial {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(clip_ui::ui_ext::CONTROL_ICON_SIZE));
                    ui.label("Preparing schematic…");
                });
            }
            return true;
        };
        let is_current = *active_key == key;
        let ready = match result {
            Ok(ready) => ready,
            Err(reason) => {
                ui.label(reason);
                if ui
                    .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "View source"))
                    .clicked()
                {
                    state.show_spice_source = true;
                }
                return true;
            }
        };
        let layout = StudioPanelLayout::default().with_left().allocate_resizable(
            ui,
            palette,
            "eda/spice_schematic",
        );
        if let Some(left) = layout.left {
            StudioPanelLayout::show_region(ui, left, |ui| {
                ui.add_enabled_ui(is_current, |ui| {
                    match ready.inspect(ui, state.selected_line) {
                        Action::Select(line) => state.select_line(line),
                        Action::Source(line) => {
                            state.select_line(line);
                            state.show_spice_source = true;
                        }
                        Action::Definition(index) => {
                            self.scope = Some(index);
                            ui.ctx().request_repaint();
                        }
                        Action::None => {}
                    }
                });
            });
        }
        StudioPanelLayout::show_region(ui, layout.center, |ui| {
            ui.add_enabled_ui(is_current, |ui| {
                if let Some(line) =
                    ready.canvas(ui, &mut self.zoom, &mut self.pan, state.selected_line)
                {
                    state.select_line(line);
                }
            });
        });
        true
    }

    fn controls(
        &mut self,
        ui: &mut Ui,
        net: &SpiceNetlistDocument,
        key: SheetKey,
        show_source: &mut bool,
    ) {
        let previous_scope = self.scope;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(show_source, false, "Schematic");
            ui.selectable_value(show_source, true, "Source");
            if *show_source || (key != SheetKey::Saved && net.no_circuit_reason().is_some()) {
                return;
            }
            ui.separator();
            ui.weak(if key == SheetKey::Saved {
                "Saved drawing"
            } else {
                "Generated from netlist"
            });
            if key != SheetKey::Saved && !net.subcircuits.is_empty() {
                egui::ComboBox::new("generated-spice-scope", "Circuit")
                    .selected_text(
                        self.scope
                            .and_then(|i| net.subcircuits.get(i))
                            .map_or("Top level", |s| s.name.as_str()),
                    )
                    .show_ui(ui, |ui| {
                        if net.component_count > 0 {
                            ui.selectable_value(&mut self.scope, None, "Top level");
                        }
                        for (index, sub) in net.subcircuits.iter().enumerate().take(128) {
                            ui.selectable_value(&mut self.scope, Some(index), &sub.name);
                        }
                    });
            }
            if ui
                .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Fit"))
                .clicked()
            {
                self.fit();
            }
            clip_ui::ui_ext::loading_icon_slot(
                ui,
                ui.scope_id().with("spice-schematic-busy"),
                self.pending.is_some(),
                "Preparing schematic…",
            );
        });
        ui.separator();
        if self.scope != previous_scope {
            ui.ctx().request_repaint();
        }
    }

    fn fit(&mut self) {
        self.pan = Vec2::ZERO;
        self.zoom = 1.0;
    }

    fn update(
        &mut self,
        ctx: &egui::Context,
        key: SheetKey,
        origin: &FileSource,
        saved: Option<&CompanionLink>,
        deck: &Arc<Document>,
    ) {
        if self
            .active
            .as_ref()
            .is_some_and(|(active, _)| *active == key)
        {
            return;
        }
        match poll_current(ctx, &mut self.pending, &key) {
            Poll::Pending => return,
            Poll::Ready(Some(result)) => {
                self.active = Some((key, result));
                self.fit();
                return;
            }
            Poll::Ready(None) => {}
        }
        self.active = None;
        let pool = match (key, deck.as_ref()) {
            (SheetKey::Generated(scope), Document::SpiceNetlist(net))
                if net.expensive_schematic(scope) =>
            {
                &*LARGE_SPICE_JOBS
            }
            _ => &*JOBS,
        };
        let deck = Arc::clone(deck);
        let source = saved.map(|link| link.source.clone());
        let origin = origin.clone();
        let work = move |cancel: &AtomicBool| prepare(key, &deck, source.as_ref(), &origin, cancel);
        let task = if key == SheetKey::Saved {
            Task::start_unbounded(pool, work)
        } else {
            let timeout = Duration::from_secs(SPICE_LAYOUT_SECONDS);
            Task::start(pool, timeout, work).with_response_deadline(timeout)
        };
        self.pending = Some(AsyncSlot::new(key, task));
        ctx.request_repaint_after(RASTER_REPAINT);
    }
}

fn prepare(
    key: SheetKey,
    deck: &Document,
    source: Option<&FileSource>,
    origin: &FileSource,
    cancel: &AtomicBool,
) -> Result<Ready, String> {
    match key {
        SheetKey::Saved => {
            let source = source.ok_or("The saved schematic is unavailable")?;
            origin.check()?;
            source.check()?;
            let (doc, observed) = read_viewer_document(source.path(), cancel)?;
            if &observed != source {
                return Err("The saved schematic changed. Reopen the deck to refresh it.".into());
            }
            let Document::LtspiceSchematic(sheet) = doc else {
                return Err("The companion is no longer an LTspice schematic".into());
            };
            origin.check()?;
            Ok(Ready {
                drawing: Drawing::schematic(&sheet.scene, sheet.bounds, cancel)?,
                devices: Vec::new(),
                omitted: Vec::new(),
                missing_symbols: sheet.unresolved,
                drawing_limited: sheet.limited,
                external_definitions: 0,
                label_fallbacks: 0,
            })
        }
        SheetKey::Generated(scope) => {
            let Document::SpiceNetlist(net) = deck else {
                return Err("The circuit deck is unavailable".into());
            };
            let sheet = generate(net, scope, cancel)?;
            Ok(Ready {
                drawing: Drawing::schematic(&sheet.scene, sheet.bounds, cancel)?,
                devices: sheet.devices,
                omitted: sheet.omitted,
                missing_symbols: Vec::new(),
                drawing_limited: sheet.limited,
                external_definitions: sheet.external_definitions,
                label_fallbacks: sheet.label_fallbacks,
            })
        }
    }
}

enum Action {
    None,
    Select(usize),
    Source(usize),
    Definition(usize),
}

impl Ready {
    fn inspect(&self, ui: &mut Ui, selected: Option<usize>) -> Action {
        let mut action = Action::None;
        egui::ScrollArea::vertical().id_salt("spice-schematic-detail").show(ui, |ui| {
            if let Some(device) = self.devices.iter().find(|device| Some(device.line) == selected) {
                action = inspect_device(ui, device);
                ui.separator();
            }
            if self.external_definitions > 0 {
                ui.weak(format!("{} instances have pins from the deck and external or unavailable definitions", self.external_definitions));
            }
            if self.label_fallbacks > 0 {
                ui.weak(format!("{} nets use labels to avoid ambiguous wiring", self.label_fallbacks));
            }
            if !self.omitted.is_empty() {
                ui.collapsing(format!("{} cards omitted", self.omitted.len()), |ui| {
                    for (line, card) in self.omitted.iter().take(128) {
                        if ui.link(format!("Line {line} · {card}")).clicked() {
                            action = Action::Source(*line);
                        }
                    }
                });
            }
            if !self.missing_symbols.is_empty() {
                ui.strong("Missing local symbols");
                for name in &self.missing_symbols { ui.label(name); }
            }
            if self.drawing_limited {
                ui.weak(if self.devices.is_empty() {
                    "The saved drawing reached the preview limits."
                } else {
                    "Partial schematic · drawing reached the preview limit."
                });
            }
            if !self.devices.is_empty() {
                ui.strong("Devices");
                let height = ui.spacing().interact_size.y;
                egui::ScrollArea::vertical().id_salt("spice-schematic-devices").max_height(330.0)
                    .show_rows(ui, height, self.devices.len(), |ui, rows| {
                        for index in rows {
                            let device = &self.devices[index];
                            if ui.selectable_label(selected == Some(device.line), &device.name).clicked() {
                                action = Action::Select(device.line);
                            }
                        }
                    });
            }
        });
        action
    }

    fn canvas(
        &self,
        ui: &mut Ui,
        zoom: &mut f32,
        pan: &mut Vec2,
        selected: Option<usize>,
    ) -> Option<usize> {
        let (rect, response) =
            ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Circuit drawing"));
        eda_pan_zoom_canvas(ui, rect, rect.center(), &response, zoom, pan);
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let mapping = self.drawing.paint(&painter, rect, *zoom, *pan)?;
        let device_rect = |device: &DeviceLocation| {
            let [x0, y0, x1, y1] = device.bounds;
            Rect::from_two_pos(mapping.screen([x0, y0]), mapping.screen([x1, y1]))
        };
        if let Some(device) = self
            .devices
            .iter()
            .find(|device| Some(device.line) == selected)
        {
            painter.rect_stroke(
                device_rect(device).expand(3.0),
                3.0,
                Stroke::new(1.0, Color32::LIGHT_BLUE),
                egui::StrokeKind::Outside,
            );
        }
        let pointer = response.hover_pos()?;
        let device = self
            .devices
            .iter()
            .find(|device| device_rect(device).contains(pointer))?;
        let clicked = response.clicked();
        response.on_hover_text(&device.card);
        clicked.then_some(device.line)
    }
}

fn inspect_device(ui: &mut Ui, device: &DeviceLocation) -> Action {
    ui.strong(&device.name);
    ui.add(egui::Label::new(egui::RichText::new(&device.card).monospace()).wrap());
    for (pin, net) in &device.terminals {
        ui.label(format!("{pin} · {net}"));
    }
    if ui.link(format!("Source line {}", device.line)).clicked() {
        return Action::Source(device.line);
    }
    if let Some(index) = device.definition
        && ui
            .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Open definition"))
            .clicked()
    {
        return Action::Definition(index);
    }
    Action::None
}
