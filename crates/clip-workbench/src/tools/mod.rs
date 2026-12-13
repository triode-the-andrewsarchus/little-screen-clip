//! Lazy, offline Unicode explorer for the Tools tab.
mod index;
mod preview;
mod sketch;

use crate::{AppPalette, BackgroundJobs, hex_to_c32};
use egui::{Color32, Rect, Sense, Ui, Vec2, vec2};
use index::{Glyph, Query, START};
use little_clip_core::jobs::task::Task;
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

type Catalog = Arc<Vec<Glyph>>;
struct Matches {
    catalog: Catalog,
    indices: Vec<usize>,
}

pub(super) struct Tools {
    data: Option<Matches>,
    pending: Option<Task<Matches>>,
    error: Option<String>,
    query: Query,
    text: String,
    category: &'static str,
    selected: char,
    history: Vec<char>,
    forward: Vec<char>,
    drawing: bool,
    sketch: sketch::Sketch,
    preview: preview::Preview,
    textures: HashMap<char, egui::TextureHandle>,
    copied: Option<Instant>,
    reset_scroll: bool,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            data: None,
            pending: None,
            error: None,
            query: Query::Similar(START),
            text: String::new(),
            category: "All",
            selected: START,
            history: Vec::new(),
            forward: Vec::new(),
            drawing: false,
            sketch: Default::default(),
            preview: Default::default(),
            textures: HashMap::new(),
            copied: None,
            reset_scroll: false,
        }
    }
}

impl Tools {
    fn request(&mut self, query: Query) {
        self.error = None;
        self.query = query.clone();
        let catalog = self.data.as_ref().map(|d| d.catalog.clone());
        let category = self.category;
        self.pending = Some(Task::start_unbounded(BackgroundJobs::global(), move |_| {
            let catalog = catalog.unwrap_or_else(|| Arc::new(index::load()));
            let indices = index::search(&catalog, &query, category);
            Matches { catalog, indices }
        }));
    }

    fn navigate(&mut self, ch: char) {
        self.selected = ch;
        self.text.clear();
        self.drawing = false;
        self.sketch = Default::default();
        self.request(Query::Similar(ch));
    }

    pub(super) fn show(&mut self, ui: &mut Ui, palette: &AppPalette) {
        if let Some(result) = self.pending.as_ref().and_then(Task::poll) {
            self.pending = None;
            match result {
                Ok(data) => {
                    self.data = Some(data);
                    self.reset_scroll = true;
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
            ui.heading("Character explorer");
            let input = ui.add(
                egui::TextEdit::singleline(&mut self.text)
                    .id_salt("glyph_search")
                    .hint_text("Name, character or U+18EE")
                    .char_limit(100)
                    .desired_width((ui.available_width() - 278.).clamp(170., 440.)),
            );
            if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) {
                input.request_focus();
            }
            if input.changed() {
                self.drawing = false;
                self.request(Query::Text(self.text.clone()));
            }
            if input.lost_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                && self.pending.is_none()
                && let Some(data) = &self.data
                && let Some(&id) = data.indices.first()
            {
                self.select(data.catalog[id].ch);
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
                self.request(Query::Similar(self.selected));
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
            if let Some(shape) = self.sketch.show(ui, rect, ink) {
                self.request(Query::Sketch(shape));
            }
            if ui.button("Clear drawing").clicked() {
                self.sketch = Default::default();
                self.request(Query::Similar(self.selected));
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
        if ui.button("Similar shapes").clicked() {
            self.navigate(glyph.ch);
        }
        if ui.button("Same block").clicked() {
            self.text.clear();
            self.category = "All";
            self.request(Query::Block(glyph.block.clone()));
        }
    }

    fn results(&mut self, ui: &mut Ui, palette: &AppPalette) {
        let data = self.data.as_ref().unwrap();
        ui.horizontal_wrapped(|ui| {
            let title = match &self.query {
                Query::Similar(_) => "Similar shapes",
                Query::Block(block) => block.as_str(),
                Query::Sketch(_) => "Sketch matches",
                Query::Text(s) if s.is_empty() => "Character atlas",
                Query::Text(_) => "Search results",
            };
            ui.strong(title);
            if self.pending.is_some() {
                ui.spinner();
            } else {
                ui.weak(data.indices.len().to_string());
            }
            if self
                .copied
                .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
            {
                ui.label("Copied");
            }
        });
        if self.pending.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(25));
            return;
        }
        if data.indices.is_empty() {
            ui.label("No matches. Try a different name or category.");
            return;
        }
        let mut scroll = egui::ScrollArea::vertical().id_salt("glyph_grid");
        if std::mem::take(&mut self.reset_scroll) {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        let gap = ui.spacing().item_spacing.x;
        let cols = ((ui.available_width() - 16.) / (62. + gap)).floor().max(1.) as usize;
        let mut action = None;
        if self.textures.len() > 512 {
            self.textures.clear();
        }
        scroll.show_rows(ui, 68., data.indices.len().div_ceil(cols), |ui, rows| {
            let width = (ui.available_width() - 16. + gap) / cols as f32 - gap;
            for row in rows {
                ui.horizontal(|ui| {
                    for &i in data.indices.iter().skip(row * cols).take(cols) {
                        let g = &data.catalog[i];
                        let response = glyph_tile(ui, &mut self.textures, g, width, palette);
                        if response.clicked() || response.secondary_clicked() {
                            action = Some((g.ch, response.secondary_clicked()));
                        }
                    }
                });
            }
        });
        if let Some((ch, copy)) = action {
            if copy {
                self.copy(ui, ch.to_string());
            } else {
                self.select(ch);
            }
        }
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
    ui.painter().image(
        handle.id(),
        rect,
        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        ink,
    );
}

fn glyph_tile(
    ui: &mut Ui,
    cache: &mut HashMap<char, egui::TextureHandle>,
    g: &Glyph,
    width: f32,
    palette: &AppPalette,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 68.), Sense::click());
    let fill = if response.hovered() {
        ui.visuals().widgets.hovered.bg_fill
    } else {
        hex_to_c32(&palette.colors.surface_panel)
    };
    ui.painter().rect_filled(rect, 5., fill);
    let tile = Rect::from_center_size(rect.center() - vec2(0., 8.), Vec2::splat(36.));
    paint(ui, cache, g, tile, hex_to_c32(&palette.colors.text_primary));
    ui.painter().text(
        rect.center_bottom() - vec2(0., 4.),
        egui::Align2::CENTER_BOTTOM,
        format!("{:04X}", g.ch as u32),
        egui::FontId::monospace(11.),
        hex_to_c32(&palette.colors.text_secondary),
    );
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &g.name));
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_ui(|ui| {
            ui.strong(&g.name);
            ui.label(&g.block);
        })
}
