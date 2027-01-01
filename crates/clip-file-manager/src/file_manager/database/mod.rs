//! Table selection, bounded row browsing and declared schema relationships.
mod model;
use super::{filesystem::Entry, media::PreviewData, preview_job::Task, shelf::preview::Ready};
use crate::{
    icons::Icon,
    shell::{StudioPanelLayout, StudioShell},
    spreadsheet_view::InlineSpreadsheetPreview,
    ui_appearance::WorkbenchColors,
};
use clip_ui::buttons::ButtonRole;
use little_clip_core::{BackgroundJobs, palette::AppPalette};
use little_clip_ops::spreadsheet::{SpreadsheetData, SpreadsheetSheet};
pub(super) use model::inventory;
use model::{Document, PAGE_ROWS, Page, Table, clipped};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub(super) struct Summary {
    tables: Vec<(String, String, usize)>,
    total: usize,
}
pub(super) fn load(path: &Path, token: &AtomicBool) -> PreviewData {
    let mut data = PreviewData::new(String::new(), "SQLite".into(), Icon::Text);
    if token.load(Ordering::Relaxed) {
        return data;
    }
    match Document::read(path, token) {
        Ok(document) if !token.load(Ordering::Relaxed) => {
            data.detail = format!(
                "{} objects{} · checkpointed main file",
                document.tables.len(),
                if document.truncated { "+" } else { "" }
            );
            data.payload =
                crate::file_manager::media::PreviewPayload::Database(Arc::new(Summary {
                    total: document.tables.len(),
                    tables: document
                        .tables
                        .iter()
                        .take(16)
                        .map(|table| {
                            (
                                clipped(&table.name),
                                table.kind.clone(),
                                table.columns.len(),
                            )
                        })
                        .collect(),
                }));
        }
        Err(error) => data.detail = error,
        _ => (),
    }
    data
}
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Rows,
    Schema,
}
pub(super) struct Viewer {
    document: Arc<Document>,
    selected: usize,
    loaded_table: Option<usize>,
    mode: Mode,
    page: Option<Page>,
    grid: Option<InlineSpreadsheetPreview>,
    task: Option<Task<Result<Page, String>>>,
    error: Option<String>,
}
impl Viewer {
    pub fn load(path: &Path, token: &AtomicBool) -> Result<Self, String> {
        let document = Arc::new(Document::read(path, token)?);
        let mut viewer = Self {
            document,
            selected: 0,
            loaded_table: None,
            mode: Mode::Rows,
            page: None,
            grid: None,
            task: None,
            error: None,
        };
        viewer.select(0);
        Ok(viewer)
    }
    pub fn select(&mut self, index: usize) {
        if index >= self.document.tables.len() {
            return;
        }
        self.selected = index;
        self.request(0);
    }
    fn request(&mut self, offset: usize) {
        self.task = None;
        self.error = None;
        let document = self.document.clone();
        let index = self.selected;
        self.task = Some(Task::start(
            BackgroundJobs::global(),
            Duration::from_secs(10),
            move |token| {
                if token.load(Ordering::Relaxed) {
                    return Err("Table loading cancelled".into());
                }
                document.page(index, offset)
            },
        ));
    }
    pub(in crate::file_manager) fn poll(&mut self, ctx: &egui::Context) {
        let Some(task) = &self.task else {
            return;
        };
        let Some(result) = task.poll() else {
            ctx.request_repaint_after(Duration::from_millis(25));
            return;
        };
        self.task = None;
        match result.map_err(|e| e.to_string()).and_then(|page| page) {
            Ok(page) => {
                self.loaded_table = Some(self.selected);
                let mut rows = Vec::with_capacity(page.rows.len() + 1);
                rows.push(page.columns.clone());
                rows.extend(page.rows.iter().cloned());
                let data = SpreadsheetData {
                    title: String::new(),
                    sheets: vec![SpreadsheetSheet::new(
                        self.document.tables[self.selected].name.clone(),
                        rows,
                    )],
                };
                self.grid = Some(InlineSpreadsheetPreview::new(
                    Arc::new(data),
                    egui::vec2(800.0, 500.0),
                ));
                self.page = Some(page);
            }
            Err(error) => {
                self.error = Some(error);
                if self.loaded_table != Some(self.selected) {
                    self.page = None;
                    self.grid = None;
                }
            }
        }
    }
    pub fn ui(&mut self, ui: &mut egui::Ui, close: &mut bool, palette: &AppPalette) {
        let mode_badge = if self.document.wal {
            "Read-only · main file (WAL excluded)"
        } else {
            "Read-only · main file"
        };
        let version_badge = format!(
            "v{} · app {}",
            self.document.user_version, self.document.application_id
        );
        StudioShell::new("Database", Icon::Text, palette, close)
            .with_badge(mode_badge, None)
            .with_badge(version_badge, None)
            .render_header(ui, |ui| {
                clip_ui::buttons::choice(ui, &mut self.mode, Mode::Schema, "Schema");
                clip_ui::buttons::choice(ui, &mut self.mode, Mode::Rows, "Rows");
            });
        if self.document.truncated {
            ui.label("Object list is limited to the first 512 names.");
        }
        let layout = StudioPanelLayout::default().with_left().allocate_resizable(
            ui,
            palette,
            "database/mod",
        );
        if let Some(left) = layout.left {
            ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
                ui.set_clip_rect(left.intersect(ui.clip_rect()));
                self.tables(ui);
            });
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(layout.center), |ui| {
            ui.set_clip_rect(layout.center.intersect(ui.clip_rect()));
            let Some(table) = self.document.tables.get(self.selected) else {
                clip_ui::ui_ext::empty_state(
                    ui,
                    crate::icons::Icon::Text,
                    "No table or view objects",
                    None,
                    clip_ui::ui_appearance::palette_for_ui(ui),
                );
                return;
            };
            if self.mode == Mode::Schema {
                if let Some(name) = schema(ui, table)
                    && let Some(index) = self
                        .document
                        .tables
                        .iter()
                        .position(|table| table.name == name)
                {
                    self.select(index);
                }
                return;
            }
            self.rows(ui, palette);
        });
    }
    fn rows(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        ui.heading(clipped(&self.document.tables[self.selected].name));
        let mut offset = None;
        let loading = self.task.is_some();
        ui.horizontal_wrapped(|ui| {
            ui.set_min_height(clip_ui::ui_ext::CONTROL_HEIGHT);
            let prev_enabled = !loading && self.page.as_ref().is_some_and(|page| page.offset > 0);
            if ui
                .add_enabled(
                    prev_enabled,
                    ButtonRole::Secondary.button("Previous rows", palette),
                )
                .clicked()
                && let Some(page) = &self.page
            {
                offset = Some(page.offset.saturating_sub(PAGE_ROWS));
            }
            ui.label(match &self.page {
                Some(page) if page.rows.is_empty() => "No rows".into(),
                Some(page) => format!(
                    "Rows {}–{}{}",
                    page.offset + 1,
                    page.offset + page.rows.len(),
                    if page.more { " · more available" } else { "" }
                ),
                None => "—".into(),
            });
            let next_enabled = !loading && self.page.as_ref().is_some_and(|page| page.more);
            if ui
                .add_enabled(
                    next_enabled,
                    ButtonRole::Secondary.button("Next rows", palette),
                )
                .clicked()
                && let Some(page) = &self.page
            {
                offset = Some(page.offset + PAGE_ROWS);
            }
            clip_ui::ui_ext::loading_slot(
                ui,
                ui.scope_id().with("database-rows-load"),
                loading,
                Some("Loading rows…"),
                120.0,
                palette,
            );
        });
        if self.page.as_ref().is_some_and(|page| page.limited_columns) {
            ui.label("First 32 ordinary columns shown; see Schema for the complete column list.");
        }
        ui.label(
            "Long text is clipped; BLOBs show byte counts. Row order is the snapshot's scan order.",
        );
        if let Some(offset) = offset {
            self.request(offset);
        }
        if let Some(error) = &self.error {
            ui.colored_label(WorkbenchColors::from_palette(palette).warning, error);
        }
        if let Some(grid) = &mut self.grid {
            ui.add_enabled_ui(!loading, |ui| {
                grid.resize(ui.available_size().max(egui::vec2(1.0, 1.0)));
                grid.show(ui, palette);
            });
        }
    }
    fn tables(&mut self, ui: &mut egui::Ui) {
        ui.heading("Objects");
        let height = crate::ui_ext::selectable_text_row_height(ui, 28.0);
        let mut selected = None;
        egui::ScrollArea::vertical()
            .id_salt("database-tables")
            .auto_shrink([false, false])
            .min_scrolled_height(0.0)
            .show_rows(ui, height, self.document.tables.len(), |ui, rows| {
                for index in rows {
                    let table = &self.document.tables[index];
                    if crate::ui_ext::selectable_text_row(
                        ui,
                        clipped(&table.name),
                        index == self.selected,
                        height,
                    )
                    .on_hover_text(format!("{} · {} columns", table.kind, table.columns.len()))
                    .clicked()
                        && index != self.selected
                    {
                        selected = Some(index);
                    }
                }
            });
        if let Some(index) = selected {
            self.select(index);
        }
    }
}
fn schema(ui: &mut egui::Ui, table: &Table) -> Option<String> {
    let mut chosen = None;
    egui::ScrollArea::vertical()
        .id_salt("database-schema")
        .auto_shrink([false, false])
        .min_scrolled_height(0.0)
        .show(ui, |ui| {
            ui.heading(clipped(&table.name));
            ui.label(&table.kind);
            if !table.columns.is_empty() {
                egui::Grid::new("database-columns")
                    .striped(true)
                    .show(ui, |ui| {
                        ui.strong("Column");
                        ui.strong("Declared type");
                        ui.strong("Constraints");
                        ui.end_row();
                        for column in &table.columns {
                            ui.label(clipped(&column.name));
                            ui.label(clipped(&column.kind));
                            ui.label(format!(
                                "{}{}{}",
                                if column.primary { "Primary key " } else { "" },
                                if column.required { "Not null " } else { "" },
                                if column.hidden {
                                    "Generated/hidden"
                                } else {
                                    ""
                                }
                            ));
                            ui.end_row();
                        }
                    });
            }
            if !table.relationships.is_empty() {
                ui.separator();
                ui.strong("Declared foreign keys");
                for (source, target, column) in &table.relationships {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("{} →", clipped(source)));
                        if ui
                            .button(clipped(target))
                            .on_hover_text("Inspect the referenced table")
                            .clicked()
                        {
                            chosen = Some(target.clone());
                        }
                        ui.label(format!(". {}", clipped(column)));
                    });
                }
            }
            ui.separator();
            ui.strong("Stored definition");
            ui.add(egui::Label::new(egui::RichText::new(&table.sql).monospace()).wrap());
        });
    chosen
}
pub(super) fn show_list(
    ui: &mut egui::Ui,
    row: egui::Rect,
    entry: &Entry,
    columns: super::ui::ListColumns,
    ready: Option<&Ready>,
    colors: WorkbenchColors,
) -> Option<usize> {
    let strip = super::ui::information_strip(
        ui,
        row,
        entry,
        ready.map_or("SQLite schema", |r| &r.data.detail),
        Some(columns),
        colors,
    );
    ui.painter().rect_filled(strip, 2.0, colors.recessed);
    let summary = ready.and_then(|r| r.data.database())?;
    let mut x = strip.left() + 4.0;
    let mut hovered = None;
    for (index, (name, kind, count)) in summary.tables.iter().enumerate() {
        let width = 180.0;
        if x + width > strip.right() {
            break;
        }
        let rect = egui::Rect::from_min_size(
            egui::pos2(x, strip.top() + 4.0),
            egui::vec2(width, strip.height() - 8.0),
        );
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, 3.0, colors.accent.gamma_multiply(0.18));
        painter.text(
            rect.left_top() + egui::vec2(6.0, 4.0),
            egui::Align2::LEFT_TOP,
            name,
            egui::TextStyle::Body.resolve(ui.style()),
            colors.text_primary,
        );
        painter.text(
            rect.left_top() + egui::vec2(6.0, 28.0),
            egui::Align2::LEFT_TOP,
            if kind == "table" {
                format!("{kind} · {count} columns")
            } else {
                format!("{kind} · metadata only")
            },
            egui::TextStyle::Small.resolve(ui.style()),
            colors.text_secondary,
        );
        if super::ui::preview_hovered(ui, rect) {
            hovered = Some(index);
            egui::Tooltip::always_open(
                ui.ctx().clone(),
                ui.layer_id(),
                egui::Id::unique(("database-object", index)),
                egui::PopupAnchor::Pointer,
            )
            .show(|ui| {
                ui.label(name);
                ui.label(format!("{} schema objects total", summary.total));
            });
        }
        x += width + 4.0;
    }
    hovered
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folder_summary_and_selected_table_keep_the_same_schema_order() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/database/harbor.sqlite");
        let data = load(&path, &AtomicBool::new(false));
        let summary = data.database().unwrap();
        assert_eq!(summary.total, 3);
        assert_eq!(summary.tables[1].0, "sailings");
        let mut viewer = Viewer::load(&path, &AtomicBool::new(false)).unwrap();
        viewer.select(1);
        assert_eq!(viewer.document.tables[viewer.selected].name, "sailings");
        viewer.select(usize::MAX);
        assert_eq!(viewer.selected, 1);
        assert!(
            (little_clip_core::file_format::Format::for_path(Path::new("SAVED.SQLITE3"))
                == Some(little_clip_core::file_format::Format::Database))
        );
        assert!(
            !(little_clip_core::file_format::Format::for_path(Path::new("saved.parquet"))
                == Some(little_clip_core::file_format::Format::Database))
        );
        assert!(load(&path, &AtomicBool::new(true)).database().is_none());
    }

    #[test]
    fn switching_tables_retains_prior_page_and_grid_while_loading() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/database/harbor.sqlite");
        let mut viewer = Viewer::load(&path, &AtomicBool::new(false)).unwrap();
        let ctx = egui::Context::default();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while viewer.task.is_some() {
            viewer.poll(&ctx);
            assert!(
                std::time::Instant::now() < deadline,
                "initial table page did not load"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(viewer.page.is_some());
        assert!(viewer.grid.is_some());

        viewer.select(1);
        assert!(viewer.task.is_some());
        assert!(viewer.page.is_some());
        assert!(viewer.grid.is_some());
    }
}
