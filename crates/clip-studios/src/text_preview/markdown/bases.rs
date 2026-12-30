//! Shared interactive presentation for local Base snapshots and Markdown embeds.
mod embeds;
use clip_file_formats::bases::{Row, Sheet, Snapshot};
use egui::{self, Ui};
pub(super) use embeds::{Cache, reference};
use std::{cmp::Ordering, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Table,
    Cards,
    List,
}

impl Layout {
    fn preferred(kind: &str) -> Self {
        match kind {
            "cards" => Self::Cards,
            "list" => Self::List,
            _ => Self::Table,
        }
    }
}

/// Read-only controls over an already evaluated, bounded note snapshot.
pub struct BasePreview {
    data: Arc<Snapshot>,
    view: usize,
    layout: Layout,
    criteria: String,
    search: String,
    sort: Option<(usize, bool)>,
    order: Vec<usize>,
    selected: Option<usize>,
}

impl BasePreview {
    /// Start on the requested named view, or the first view if the embed omitted it.
    pub fn new(data: Snapshot, name: Option<&str>) -> Result<Self, String> {
        let view = match name {
            Some(name) => data
                .base
                .views
                .iter()
                .position(|v| v.name == name)
                .ok_or_else(|| format!("No view named {name}"))?,
            None => 0,
        };
        let first = data.base.views.get(view).ok_or("Missing Base view")?;
        let layout = Layout::preferred(&first.kind);
        let mut state = Self {
            data: Arc::new(data),
            view,
            layout,
            criteria: String::new(),
            search: String::new(),
            sort: None,
            order: Vec::new(),
            selected: None,
        };
        state.rebuild();
        Ok(state)
    }

    fn rebuild(&mut self) {
        self.order.clear();
        self.selected = None;
        let Ok(sheet) = &self.data.sheets[self.view] else {
            return;
        };
        self.criteria = self.data.base.criteria_with_sort(
            &self.data.base.views[self.view],
            self.sort
                .map(|(column, descending)| (sheet.columns[column].as_str(), descending)),
        );
        let needle = self.search.trim().to_lowercase();
        for (index, row) in sheet.rows.iter().enumerate() {
            if needle.is_empty()
                || row.path.to_lowercase().contains(&needle)
                || row
                    .values
                    .iter()
                    .any(|s| s.to_lowercase().contains(&needle))
            {
                self.order.push(index);
            }
        }
        if let Some((column, descending)) = self.sort {
            self.order.sort_by(|a, b| {
                let order = compare_cells(
                    &sheet.rows[*a].values[column],
                    &sheet.rows[*b].values[column],
                );
                if descending { order.reverse() } else { order }
            });
        }
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        let old = self.view;
        ui.horizontal_wrapped(|ui| {
            for (index, view) in self.data.base.views.iter().enumerate() {
                ui.selectable_value(&mut self.view, index, &view.name)
                    .on_hover_text(&view.kind);
            }
        });
        if old != self.view {
            self.layout = Layout::preferred(&self.data.base.views[self.view].kind);
            self.sort = None;
            self.search.clear();
            self.rebuild();
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.layout, Layout::Table, "Table");
            ui.selectable_value(&mut self.layout, Layout::Cards, "Cards");
            ui.selectable_value(&mut self.layout, Layout::List, "List");
            ui.separator();
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("Find in view")
                        .desired_width(144.)
                        .char_limit(128),
                )
                .changed()
            {
                self.rebuild();
            }
            if let Ok(sheet) = &self.data.sheets[self.view] {
                ui.weak(format!("{} / {} rows", self.order.len(), sheet.rows.len()));
            }
            if self.sort.is_some() && ui.button("Reset order").clicked() {
                self.sort = None;
                self.rebuild();
            }
        });
    }

    /// Render in a standalone viewer or within a Markdown reading column.
    pub fn ui(&mut self, ui: &mut Ui, height: f32) {
        let top = ui.cursor().top();
        self.toolbar(ui);
        let snapshot = self.data.clone();
        let view = &snapshot.base.views[self.view];
        let Ok(sheet) = &snapshot.sheets[self.view] else {
            if let Err(e) = &self.data.sheets[self.view] {
                ui.colored_label(ui.visuals().warn_fg_color, e);
            }
            return;
        };
        ui.weak(&self.data.coverage);
        ui.add(egui::Label::new(&self.criteria).truncate())
            .on_hover_text(&self.criteria);
        if !matches!(view.kind.as_str(), "table" | "cards" | "list") {
            ui.weak(format!(
                "{} layout unavailable · using standard views",
                view.kind
            ));
        }
        for warning in &sheet.warnings {
            ui.colored_label(ui.visuals().warn_fg_color, warning);
        }
        if let Some(index) = self.selected {
            ui.horizontal(|ui| {
                if ui.small_button("×").clicked() {
                    self.selected = None;
                }
                ui.add(egui::Label::new(&sheet.rows[index].path).truncate());
            });
        }
        let mut sort = None;
        let available = (height - (ui.cursor().top() - top) - 6.).max(64.);
        egui::ScrollArea::both()
            .id_salt(("base-results", self.view, self.layout as u8))
            .auto_shrink([false, true])
            // A Markdown block inside an outer scroller may start with no
            // allocated height. Give the results room before measuring it.
            .min_scrolled_height(available.min(280.))
            .max_height(available)
            .show(ui, |ui| {
                match self.layout {
                    Layout::Table => sort = self.table(ui, sheet),
                    Layout::Cards => self.cards(ui, sheet),
                    Layout::List => self.list(ui, sheet),
                }
                if self.order.is_empty() {
                    ui.weak("No matching notes in this snapshot");
                }
            });
        if let Some(index) = sort {
            self.sort = Some((index, self.sort == Some((index, false))));
            self.rebuild();
        }
    }

    fn table_header(&self, ui: &mut Ui, sheet: &Sheet, width: f32, grouped: bool) -> Option<usize> {
        let mut clicked = None;
        if grouped {
            ui.strong("Group");
        }
        for (i, key) in sheet.columns.iter().enumerate() {
            let marker = match self.sort {
                Some((j, true)) if j == i => " ↓",
                Some((j, false)) if j == i => " ↑",
                _ => "",
            };
            if ui
                .add_sized(
                    [width, 24.],
                    egui::Button::new(format!("{key}{marker}")).truncate(),
                )
                .on_hover_text("Sort by this property")
                .clicked()
            {
                clicked = Some(i)
            }
        }
        ui.end_row();
        clicked
    }

    fn table(&mut self, ui: &mut Ui, sheet: &Sheet) -> Option<usize> {
        let mut clicked = None;
        let width =
            ((ui.available_width() - 10.) / sheet.columns.len() as f32 - 6.).clamp(120., 280.);
        let grouped = self.sort.is_none() && sheet.rows.first().is_some_and(|r| r.group.is_some());
        egui::Grid::new("base-sheet")
            .striped(true)
            .spacing(egui::vec2(6., 4.))
            .show(ui, |ui| {
                clicked = self.table_header(ui, sheet, width, grouped);
                for &index in &self.order {
                    let row = &sheet.rows[index];
                    if grouped {
                        ui.weak(row.group.as_deref().unwrap_or_default());
                    }
                    for cell in &row.values {
                        let text = if cell.is_empty() { "—" } else { cell };
                        let button =
                            egui::Button::selectable(self.selected == Some(index), text).truncate();
                        if ui
                            .add_sized([width, 23.], button)
                            .on_hover_text(text)
                            .clicked()
                        {
                            self.selected = Some(index);
                        }
                    }
                    ui.end_row();
                }
                if !sheet.summary.is_empty() && self.search.is_empty() {
                    if grouped {
                        ui.label("");
                    }
                    for cell in &sheet.summary {
                        ui.strong(cell);
                    }
                    ui.end_row();
                }
            });
        clicked
    }

    fn cards(&mut self, ui: &mut Ui, sheet: &Sheet) {
        let columns = ((ui.available_width() / 215.) as usize).clamp(1, 6);
        let width = (ui.available_width() / columns as f32 - 30.).clamp(130., 340.);
        egui::Grid::new("base-cards")
            .num_columns(columns)
            .spacing(egui::vec2(8., 8.))
            .show(ui, |ui| {
                for items in self.order.chunks(columns) {
                    for &index in items {
                        let row = &sheet.rows[index];
                        let selected = self.selected == Some(index);
                        let mut frame = egui::Frame::group(ui.style()).inner_margin(9.);
                        if selected {
                            frame = frame.fill(ui.visuals().selection.bg_fill)
                        }
                        let response = frame
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(width);
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(title(row)).strong())
                                            .truncate(),
                                    );
                                    ui.separator();
                                    for (key, text) in sheet.columns.iter().zip(&row.values).skip(1)
                                    {
                                        ui.horizontal(|ui| {
                                            ui.weak(key);
                                            ui.add(egui::Label::new(text).truncate())
                                                .on_hover_text(text);
                                        });
                                    }
                                })
                            })
                            .response;
                        if response
                            .interact(egui::Sense::click())
                            .on_hover_text(&row.path)
                            .clicked()
                        {
                            self.selected = Some(index);
                        }
                    }
                    ui.end_row();
                }
            });
    }

    fn list(&mut self, ui: &mut Ui, sheet: &Sheet) {
        for &index in &self.order {
            let row = &sheet.rows[index];
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(self.selected == Some(index), title(row))
                    .clicked()
                {
                    self.selected = Some(index);
                }
                ui.weak(row.values[1..].join("  ·  "));
            });
        }
    }
}

fn title(row: &Row) -> &str {
    row.values
        .first()
        .filter(|s| !s.is_empty())
        .unwrap_or(&row.path)
}

fn compare_cells(a: &str, b: &str) -> Ordering {
    let left = a.parse::<f64>().ok();
    let right = b.parse::<f64>().ok();
    match (left, right) {
        (Some(a), Some(b)) => a.total_cmp(&b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        _ => a.cmp(b),
    }
}
