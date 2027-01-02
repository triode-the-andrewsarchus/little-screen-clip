//! Two-level tool navigation and the offline Unicode explorer.
pub(super) mod art;
mod bits;
mod cache;
mod calc_extra;
mod calculator;
mod data;
mod developer;
mod difference;
mod file_input;
mod finder;
mod hardware;
mod history;
pub(crate) use time_tools::run_countdown_worker;
mod image_view;
mod index;
mod keyboard;
mod language_extra;
mod layout;
mod live_audio;
mod midi_monitor;
mod multisample;
use history::history;
mod map;
mod network;
pub(crate) use network::run_network_probe;
mod preview;
mod reflow;
mod roots;
mod science;
mod settings;
mod sketch;
pub(crate) mod standalone;
mod time_tools;
mod view;
mod words;

use crate::{AppPalette, BackgroundJobs, hex_to_c32};
use egui::{Color32, Rect, Sense, Ui, Vec2, vec2};
use index::{Glyph, Query, START};
use little_clip_core::jobs::task::Task;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

const GLYPH_FRACTION: f32 = 0.76;

type Catalog = Arc<Vec<Glyph>>;
struct Matches {
    query: Query,
    catalog: Catalog,
    indices: Vec<usize>,
}

impl Matches {
    fn mapped(&self) -> bool {
        matches!(self.query, Query::Similar(..) | Query::Sketch(_))
            && self.indices.len() == map::CELLS
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Category {
    #[default]
    Language,
    Art,
    Networking,
    Developer,
    Calculator,
    Audio,
    Time,
    Science,
    Data,
    Hardware,
    Maps,
    Radio,
}

#[derive(Default)]
pub(super) struct Tools {
    category: Category,
    standalone: bool,
    launch_error: Option<String>,
    pub(super) finder: finder::Finder,
    language_extra: language_extra::State,
    developer: developer::State,
    drops: file_input::Drops,
    data: data::State,
    hardware: hardware::State,
    receiver: hardware::Receiver,
    globe: Option<Box<clip_studios::geography::Viewer>>,
    model_gpu: Option<clip_studios::model3d_view::GpuRuntime>,
    globe_gpu: Option<clip_studios::geography::Runtime>,
    selected: HashMap<Category, usize>,
    audio: live_audio::State,
    midi: midi_monitor::State,
    sampler: multisample::State,
    closing: bool,
    time: time_tools::State,
    science: science::State,
    optics_glow: Option<science::GlowGpuRuntime>,
    extra: calc_extra::State,

    words: words::Words,
    pub(super) art: art::Art,
    network: network::Network,
    calculator: calculator::Calculator,

    difference: difference::Difference,
    bits: bits::BitCalculator,
    characters: Characters,
}

fn tool_tabs(ui: &mut Ui, palette: &AppPalette, id: &str, selected: &mut usize, labels: &[&str]) {
    use crate::ui_tabs::{Tab, TabBar};
    let tabs = labels
        .iter()
        .enumerate()
        .map(|(i, label)| Tab::new(i, label))
        .collect::<Vec<_>>();
    if let Some(tab) = TabBar::new(id, *selected, &tabs, palette).show(ui) {
        *selected = tab;
    }
    ui.add_space(3.);
}

impl Tools {
    pub(super) fn suspend(&mut self) {
        self.hardware.suspend();
        self.receiver.stop();
        if let Some(globe) = &mut self.globe {
            globe.suspend();
        }
        self.developer.suspend();
        self.sampler.suspend();
        self.midi.suspend();
        self.audio.suspend();
        self.art.suspend();
        self.network.suspend();
        self.difference.suspend();
    }

    pub(super) fn tick(&mut self, root: &mut Ui) {
        if self.uses_timers() {
            self.time.tick(root);
        }
        self.sampler.close_bar(root);
        self.hardware.confirm_keyboard_change(root.ctx());
    }
    /// Continue a window close that was deferred by an active editor.
    pub(super) fn resume_close(&mut self) {
        self.closing = true;
    }
    pub(super) fn closing(&mut self, ctx: &egui::Context, hold: bool) -> bool {
        self.sampler.poll(ctx);
        self.extra.geometry.export.poll(ctx);
        let requested = ctx.input(|i| i.viewport().close_requested());
        let closing = self.closing || requested;
        // Poll every independent writer even while a different one is busy.
        let pending = [
            self.uses_timers() && self.time.saving(ctx),
            self.hardware.poll_saves(ctx),
            self.globe.as_mut().is_some_and(|globe| {
                globe.poll_background(ctx);
                globe.writes_pending()
            }),
            self.network.wake.poll_save(ctx),
            self.midi.modes.poll(ctx),
            self.audio.poll_settings(ctx),
            self.bits.poll_save(ctx, closing),
            self.calculator.poll_save(ctx),
        ];
        if !closing || hold {
            return false;
        }
        self.sampler.suspend();
        self.closing = self.audio.stop_for_close()
            || self.sampler.busy()
            || pending.contains(&true)
            || self.extra.geometry.export.saving()
            || self.art.saving()
            || self.science.saving();
        if self.closing {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.request_repaint_after(Duration::from_millis(25));
        } else if self.sampler.defer_close() || self.hardware.defer_close() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        } else if !requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.closing
    }
    fn audio_page(
        &mut self,
        ui: &mut Ui,
        index: usize,
        config: &little_clip_core::config::WorkbenchConfig,
    ) {
        let midi = live_audio::TABS.len();
        if index != midi + 1 {
            self.sampler.suspend();
        }
        if index != midi {
            self.midi.suspend();
        }
        if index < midi {
            self.audio.configure(config, index);
            self.audio.show(ui, index);
            return;
        }
        self.audio.suspend();
        if index == midi {
            self.midi.enter(ui.ctx());
            self.midi.show(ui);
        } else {
            self.sampler.show(ui, &config.live_audio);
        }
    }
    fn labels(category: Category) -> Vec<&'static str> {
        match category {
            Category::Language => [
                &["Character lookup", "Word lookup"][..],
                language_extra::TABS,
            ]
            .concat(),
            Category::Calculator => [
                &["Standard", "Difference equations", "Bit math"][..],
                calc_extra::TABS,
            ]
            .concat(),
            Category::Developer => developer::TABS.to_vec(),
            Category::Data => data::TABS.to_vec(),
            Category::Hardware => hardware::TABS.to_vec(),
            Category::Maps => vec!["Globe and solar system"],
            Category::Radio => vec!["Antenna coverage", "HackRF"],
            Category::Time => time_tools::TABS.to_vec(),
            Category::Science => science::TABS.to_vec(),
            Category::Audio => [live_audio::TABS, &["MIDI", "Multisampler"]].concat(),
            _ => Vec::new(),
        }
    }
    fn navigation(&mut self, category: Category, ui: &mut Ui, palette: &AppPalette) -> usize {
        if let Some(err) = &self.launch_error
            && ui
                .horizontal(|ui| {
                    ui.colored_label(ui.visuals().error_fg_color, err);
                    ui.small_button("Dismiss").clicked()
                })
                .inner
        {
            self.launch_error = None;
        }
        if self.standalone && category != Category::Data {
            return self.selected.get(&category).copied().unwrap_or_default();
        }
        match category {
            Category::Art => self.art.tool_tabs(ui, palette),
            Category::Networking => self.network.tool_tabs(ui, palette),
            _ => {}
        }
        let selected = self.selected.entry(category).or_default();
        let labels = Self::labels(category);
        let old = *selected;
        if !labels.is_empty() {
            tool_tabs(
                ui,
                palette,
                &format!("tool_{category:?}"),
                selected,
                &labels,
            );
        }
        let i = *selected;
        if category == Category::Calculator && old != i {
            self.difference.suspend();
        }
        i
    }
    pub(super) fn show(
        &mut self,
        category: Category,
        ui: &mut Ui,
        palette: &AppPalette,
        config: &crate::AppConfig,
        slots: Option<&crate::SlotManager>,
    ) -> bool {
        if self.category != category {
            self.suspend();
            self.category = category;
        }
        let i = self.navigation(category, ui, palette);
        ui.push_id((category, i), |ui| match category {
            Category::Developer => self.developer.show(ui, i, view::hand_text(slots)),
            Category::Data => self.data.show(ui, i, slots),
            Category::Hardware => self.hardware.show(ui, i),
            Category::Radio if i == 1 => {
                if let Some(globe) = &mut self.globe {
                    globe.suspend();
                }
                self.receiver.show(ui);
            }
            Category::Maps | Category::Radio => {
                self.receiver.stop();
                let globe = self.globe.get_or_insert_with(|| {
                    Box::new(clip_studios::geography::Viewer::explorer(config.clone()))
                });
                globe.explore(ui, palette, category == Category::Radio);
            }
            Category::Time => self.time.show(ui, i),
            Category::Science => self.science.show(ui, i, slots, config, palette),
            Category::Audio => self.audio_page(ui, i, &config.workbench),
            Category::Art => self.art.show(ui, palette, slots, self.standalone),
            Category::Networking => self.network.show(ui, palette, &config.workbench),
            Category::Calculator => match i {
                0 => self.calculator.show(ui, palette),
                1 => self.difference.show(ui, palette),
                2 => self.bits.show(ui, palette),
                _ => self.extra.show(ui, i - 3),
            },
            Category::Language => match i {
                0 => self.characters.show(ui, palette),
                1 => self.words.show(ui, palette, slots),
                _ => self.language_extra.show(ui, i - 2, view::hand_text(slots)),
            },
        });
        self.follow_link(ui)
    }

    fn follow_link(&mut self, ui: &mut Ui) -> bool {
        if let Some(word) = self.language_extra.take_lookup() {
            if self.standalone {
                self.launch_error = standalone::spawn("word-lookup", Some(&word)).err();
                return false;
            }
            self.words.visit(&word);
            self.selected.insert(Category::Language, 1);
            ui.ctx().request_repaint();
        }
        if let Some(value) = self.science.take_expression() {
            if self.standalone {
                self.launch_error = standalone::spawn("standard", Some(&value)).err();
                return false;
            }
            self.calculator.insert_constant(value);
            self.selected.insert(Category::Calculator, 0);
            return true;
        }
        false
    }
}
struct Characters {
    reflow: reflow::Reflow,
    data: Option<Matches>,
    pending: Option<Task<Matches>>,
    error: Option<String>,
    query: Query,
    text: String,
    category: &'static str,
    selected: char,
    language: u8,
    visited: HashSet<char>,
    history: Vec<char>,
    forward: Vec<char>,
    drawing: bool,
    sketch: sketch::Sketch,
    accept_pending: bool,
    preview: preview::Preview,
    map_previews: preview::MapPreviews,
    textures: HashMap<char, egui::TextureHandle>,
    copied: Option<Instant>,
    reset_scroll: bool,
    zoom: bool,
}

impl Default for Characters {
    fn default() -> Self {
        Self {
            data: None,
            reflow: Default::default(),
            pending: None,
            error: None,
            query: Query::Similar(START, 50),
            language: 50,
            text: String::new(),
            category: "All",
            selected: START,
            visited: HashSet::new(),
            history: Vec::new(),
            forward: Vec::new(),
            drawing: false,
            sketch: Default::default(),
            accept_pending: false,
            preview: Default::default(),
            map_previews: Default::default(),
            textures: HashMap::new(),
            copied: None,
            reset_scroll: false,
            zoom: false,
        }
    }
}

impl Characters {
    fn request(&mut self, query: Query) {
        self.accept_pending = false;
        self.error = None;
        self.query = query.clone();
        let catalog = self.data.as_ref().map(|d| d.catalog.clone());
        let category = self.category;
        self.pending = Some(Task::start_unbounded(
            BackgroundJobs::global(),
            move |cancel| {
                let catalog = catalog.unwrap_or_else(|| Arc::new(index::load()));
                let mut indices = index::search(&catalog, &query, category);
                let mut language = 0;
                if let Query::Similar(ch, mix) = query {
                    language = mix;
                    // The anchor remains visible even when filtering neighbors to another category.
                    indices.insert(0, catalog.binary_search_by_key(&ch, |g| g.ch).unwrap());
                }
                if matches!(query, Query::Similar(..) | Query::Sketch(_)) {
                    map::arrange(&catalog, &mut indices, language, cancel);
                }
                Matches {
                    catalog,
                    indices,
                    query,
                }
            },
        ));
    }

    fn navigate(&mut self, ch: char) {
        self.selected = ch;
        self.text.clear();
        self.drawing = false;
        self.sketch = Default::default();
        self.request(Query::Similar(ch, self.language));
    }

    pub(super) fn show(&mut self, ui: &mut Ui, palette: &AppPalette) {
        if let Some(result) = self.pending.as_ref().and_then(Task::poll) {
            self.pending = None;
            match result {
                Ok(data) => {
                    self.map_previews = Default::default();
                    if let Some(old) = self.data.take()
                        && old.mapped()
                        && data.mapped()
                        && old.indices[map::CENTER] != data.indices[map::CENTER]
                        && ui.style().animation_time > 0.
                    {
                        self.reflow
                            .begin(data.indices[map::CENTER], ui.input(|i| i.time));
                    } else {
                        self.reflow = Default::default();
                    }
                    self.data = Some(data);
                    self.reset_scroll = true;
                    if std::mem::take(&mut self.accept_pending) {
                        self.accept_first();
                    }
                }
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        if let Some(error) = &self.error {
            ui.label(format!("Could not search characters: {error}"));
            if ui.button("Retry").clicked() {
                self.request(self.query.clone());
            }
            return;
        }
        if self.pending.is_some() || self.data.is_none() {
            ui.ctx().request_repaint_after(Duration::from_millis(25));
        }
        let Some(data) = &self.data else {
            if self.pending.is_none() {
                self.request(self.query.clone());
            }
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Opening character atlas…");
            });
            return;
        };
        let catalog = data.catalog.clone();
        self.toolbar(ui);
        ui.separator();
        let width = (ui.available_width() * 0.29).clamp(175., 265.);
        egui::Panel::left("glyph_inspector")
            .exact_size(width)
            .resizable(false)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("details")
                    .show(ui, |ui| {
                        let index = catalog
                            .binary_search_by_key(&self.selected, |g| g.ch)
                            .unwrap();
                        self.inspector(ui, index, &catalog[index], palette);
                    });
            });
        egui::Frame::NONE
            .inner_margin(egui::Margin {
                left: 10,
                ..Default::default()
            })
            .show(ui, |ui| self.results(ui, palette));
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let input = ui.add(
                egui::TextEdit::singleline(&mut self.text)
                    .id_salt("glyph_search")
                    .hint_text("Name, character or U+FFE9")
                    .char_limit(100)
                    .desired_width((ui.available_width() - 330.).clamp(170., 1100.)),
            );
            if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) {
                input.request_focus();
            }
            if input.changed() {
                if !self.text.trim().is_empty() {
                    self.visited.clear();
                }
                self.drawing = false;
                self.request(Query::Text(self.text.clone()));
            }
            if input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                if self.pending.is_some() {
                    self.accept_pending = true;
                } else {
                    self.accept_first();
                }
            }
            let previous = self.category;
            egui::ComboBox::from_id_salt("glyph_category")
                .selected_text(self.category)
                .show_ui(ui, |ui| {
                    for category in index::CATEGORIES {
                        ui.selectable_value(&mut self.category, category, category);
                    }
                });
            if previous != self.category {
                self.request(self.query.clone());
            }
            if ui
                .button("Browse")
                .on_hover_text("Browse the atlas in Unicode order")
                .clicked()
            {
                self.text.clear();
                self.drawing = false;
                self.request(Query::Text(String::new()));
            }
            if ui
                .selectable_label(self.drawing, "Draw")
                .on_hover_text("Sketch a shape to find similar characters")
                .clicked()
            {
                self.drawing = !self.drawing;
                self.text.clear();
                self.sketch = Default::default();
                self.request(Query::Similar(self.selected, self.language));
            }
        });
    }

    fn select(&mut self, ch: char) {
        if self.selected != ch {
            self.history.push(self.selected);
            self.forward.clear();
        }
        self.navigate(ch);
    }

    fn copy(&mut self, ui: &Ui, text: String) {
        ui.ctx().copy_text(text);
        self.copied = Some(Instant::now());
        ui.ctx().request_repaint_after(Duration::from_secs(2));
    }

    fn inspector(&mut self, ui: &mut Ui, index: usize, glyph: &Glyph, palette: &AppPalette) {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!self.history.is_empty(), egui::Button::new("Back"))
                .clicked()
            {
                self.forward.push(self.selected);
                let ch = self.history.pop().unwrap();
                self.navigate(ch);
            }
            if ui
                .add_enabled(!self.forward.is_empty(), egui::Button::new("Forward"))
                .clicked()
            {
                self.history.push(self.selected);
                let ch = self.forward.pop().unwrap();
                self.navigate(ch);
            }
        });
        let width = ui.available_width();
        let side = width.min(182.);
        let (area, _) = ui.allocate_exact_size(vec2(width, side), Sense::hover());
        let rect = Rect::from_center_size(area.center(), Vec2::splat(side));
        let ink = hex_to_c32(&palette.colors.text_primary);
        ui.painter().rect_filled(
            if self.drawing { rect } else { area },
            6.,
            hex_to_c32(&palette.colors.surface_recessed),
        );
        if self.drawing {
            if self.sketch.show(ui, rect, ink) {
                self.request(
                    self.sketch
                        .shape()
                        .map_or(Query::Similar(self.selected, self.language), Query::Sketch),
                );
            }
            ui.label("Release to search. Add another stroke to refine.");
            return;
        }
        let target = rect.shrink(side * 0.16);
        if !self.preview.show(ui, index, target, ink) {
            paint(ui, &mut self.textures, glyph, target, ink);
        }
        let code = format!("U+{:04X}", glyph.ch as u32);
        ui.monospace(&code);
        ui.strong(&glyph.name);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(clip_ui::buttons::ButtonRole::Primary.button("Copy character", palette))
                .clicked()
            {
                self.copy(ui, glyph.ch.to_string());
            }
            if ui.button("Copy code").clicked() {
                self.copy(ui, code);
            }
        });
        ui.separator();
        ui.label(format!("{} · {}", glyph.script, glyph.category));
        ui.label(&glyph.block);
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(matches!(self.query, Query::Similar(..)), "Related")
                .clicked()
            {
                self.navigate(glyph.ch);
            }
            if ui
                .selectable_label(matches!(self.query, Query::Block(_)), "Same block")
                .clicked()
            {
                self.text.clear();
                self.category = "All";
                self.request(Query::Block(glyph.block.clone()));
            }
        });
    }

    fn results(&mut self, ui: &mut Ui, palette: &AppPalette) {
        let data = self.data.as_ref().unwrap();
        let mapped = data.mapped();
        let count = data.indices.len();
        self.result_header(ui, mapped, count);
        if count == 0 {
            ui.label("No matches. Try a different name or category.");
            return;
        }
        if self.textures.len() > map::CELLS * 2 {
            let data = self.data.as_ref().unwrap();
            let visible: HashSet<_> = data
                .indices
                .iter()
                .take(map::CELLS)
                .map(|&i| data.catalog[i].ch)
                .collect();
            self.textures.retain(|ch, _| visible.contains(ch));
            self.map_previews = Default::default();
        }
        let action = if mapped {
            self.shape_map(ui, palette)
        } else {
            self.list(ui, palette)
        };
        if let Some((ch, copy)) = action {
            self.visited.insert(ch);
            if copy {
                self.copy(ui, ch.to_string());
            } else {
                self.select(ch);
            }
        }
    }

    fn accept_first(&mut self) {
        if let Some(data) = &self.data
            && let Some(&id) = data.indices.first()
        {
            self.select(data.catalog[id].ch);
        }
    }

    fn similarity_control(&mut self, ui: &mut Ui) {
        ui.spacing_mut().slider_width = (ui.available_width() * 0.37).clamp(120., 380.);
        ui.label("Visual");
        let slider = ui.add(egui::Slider::new(&mut self.language, 0..=100).show_value(false));
        let reset = view::slider_double_clicked(ui, &slider);
        if reset {
            self.language = 50;
        }
        ui.label("Language");
        if (slider.changed() || reset) && matches!(self.query, Query::Similar(..)) {
            self.request(Query::Similar(self.selected, self.language));
        }
        slider.on_hover_text(format!(
            "{}% visual · {}% language\nLanguage uses Unicode names and emoji keywords. Double-click to reset.",
            100-self.language,self.language
        ));
    }

    fn result_header(&mut self, ui: &mut Ui, mapped: bool, count: usize) {
        ui.horizontal_wrapped(|ui| {
            let query = &self.data.as_ref().unwrap().query;
            let title = match query {
                Query::Similar(..) => "Related characters",
                Query::Block(block) => block.as_str(),
                Query::Sketch(_) => "Sketch matches",
                Query::Text(s) if s.is_empty() => "Character atlas",
                Query::Text(_) => "Search results",
            };
            if matches!(query, Query::Similar(..)) && !self.drawing {
                self.similarity_control(ui);
            } else {
                ui.strong(title);
            }
            if mapped {
                if ui
                    .button(if self.zoom { "Overview" } else { "Zoom in" })
                    .clicked()
                {
                    self.zoom = !self.zoom;
                    self.reset_scroll = true;
                }
                if self.zoom && ui.button("Recenter").clicked() {
                    self.reset_scroll = true;
                }
                if self.zoom {
                    ui.weak("Drag to pan");
                }
            } else {
                ui.weak(count.to_string());
            }
            if self
                .copied
                .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
            {
                ui.label("Copied");
            }
        });
    }

    fn list(&mut self, ui: &mut Ui, palette: &AppPalette) -> Option<(char, bool)> {
        let data = self.data.as_ref().unwrap();
        let mut scroll = egui::ScrollArea::vertical().id_salt("glyph_grid");
        if std::mem::take(&mut self.reset_scroll) {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        let gap = ui.spacing().item_spacing.x;
        let cols = ((ui.available_width() - 16.) / (46. + gap)).floor().max(1.) as usize;
        let mut action = None;
        scroll.show_rows(ui, 48., data.indices.len().div_ceil(cols), |ui, rows| {
            let width = (ui.available_width() - 16. + gap) / cols as f32 - gap;
            for row in rows {
                ui.horizontal(|ui| {
                    for &i in data.indices.iter().skip(row * cols).take(cols) {
                        let g = &data.catalog[i];
                        let (_, rect) = ui.allocate_space(vec2(width, 48.));
                        action =
                            glyph_tile(ui, &mut self.textures, &self.visited, g, rect, palette)
                                .or(action);
                    }
                });
            }
        });
        action
    }

    fn shape_map(&mut self, ui: &mut Ui, palette: &AppPalette) -> Option<(char, bool)> {
        let data = self.data.as_ref().unwrap();
        let viewport = ui.available_size();
        let fit = (viewport / map::SIZE).min_elem();
        let scale = if self.zoom {
            (fit * 1.65).max(1.6)
        } else {
            fit.max(0.78)
        };
        self.map_previews
            .update(ui.ctx(), scale, data, &mut self.textures);
        let extent = map::SIZE * scale;
        let mut scroll = egui::ScrollArea::both()
            .id_salt("shape_map")
            .auto_shrink([false, false])
            .scroll_source(egui::scroll_area::ScrollSource::ALL);
        if std::mem::take(&mut self.reset_scroll) {
            scroll = scroll.scroll_offset(((extent - viewport) * 0.5).max(Vec2::ZERO));
        }
        let mut action = None;
        scroll.show(ui, |ui| {
            let (_, area) = ui.allocate_space(extent.max(viewport));
            let selected =
                self.reflow
                    .frame(ui.input(|i| i.time), &data.indices, area.center(), scale);
            if self.reflow.active() {
                ui.ctx().request_repaint();
            }
            for (cell, &(index, slot)) in self.reflow.displayed.iter().enumerate() {
                let gap = (slot.size().min_elem() * 0.085).clamp(1.5, 7.);
                let rect = slot.shrink(gap / 2.);
                action = glyph_tile(
                    ui,
                    &mut self.textures,
                    &self.visited,
                    &data.catalog[index],
                    rect,
                    palette,
                )
                .or(action);
                if cell == selected {
                    ui.painter().rect_stroke(
                        rect,
                        5.,
                        (2., hex_to_c32(&palette.harmonies.base)),
                        egui::StrokeKind::Inside,
                    );
                }
            }
        });
        action
    }
}

fn paint(
    ui: &Ui,
    cache: &mut HashMap<char, egui::TextureHandle>,
    glyph: &Glyph,
    rect: Rect,
    ink: Color32,
) {
    let handle = cache.entry(glyph.ch).or_insert_with(|| {
        let pixels = glyph.alpha().map(Color32::from_white_alpha).collect();
        ui.ctx().load_texture(
            format!("glyph-{:X}", glyph.ch as u32),
            egui::ColorImage::new([index::SIDE; 2], pixels),
            egui::TextureOptions::LINEAR,
        )
    });
    let size = handle.resolution_vec2();
    ui.painter().image(
        handle.id(),
        Rect::from_center_size(rect.center(), size * (rect.width() / size.max_elem())),
        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        ink,
    );
}

fn glyph_tile(
    ui: &mut Ui,
    cache: &mut HashMap<char, egui::TextureHandle>,
    visited: &HashSet<char>,
    g: &Glyph,
    rect: Rect,
    palette: &AppPalette,
) -> Option<(char, bool)> {
    let size = rect.size();
    let response = ui.interact(rect, ui.scope_id().with(g.ch), Sense::click());
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_ui(|ui| {
            ui.strong(&g.name);
            ui.label(format!("U+{:04X} · {}", g.ch as u32, g.block));
            ui.weak("Click to explore · right-click to copy");
        });
    if !ui.is_rect_visible(rect) {
        return None;
    }
    let fill = if response.hovered() {
        ui.visuals().widgets.hovered.bg_fill
    } else {
        hex_to_c32(&palette.colors.surface_panel)
    };
    ui.painter().rect_filled(rect, 5., fill);
    let tile = Rect::from_center_size(rect.center(), Vec2::splat(size.min_elem() * GLYPH_FRACTION));
    let ink = hex_to_c32(&palette.colors.text_primary);
    let ink = if visited.contains(&g.ch) && !response.hovered() {
        ink.gamma_multiply(0.58)
    } else {
        ink
    };
    paint(ui, cache, g, tile, ink);
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &g.name));
    (response.clicked() || response.secondary_clicked())
        .then_some((g.ch, response.secondary_clicked()))
}
