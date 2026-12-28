//! Report projections keep stable source indices for routing, probes and export.
//! Filtering, sorting and scrolling never change the underlying report.
use super::*;
use clip_harness::report::Row;
use clip_ui::ui_appearance::{WorkbenchColors, palette_for_ui};
use egui_extras::{Column, TableBuilder};
use little_clip_core::natural_sort::natural_cmp;

#[derive(Default)]
pub(in super::super) struct Sheet {
    columns: &'static [&'static str],
    query: String,
    order: Option<(usize, bool)>,
    visible: Option<Vec<usize>>,
    follow: Option<usize>,
}
impl Sheet {
    pub(in super::super) fn invalidate(&mut self) {
        self.visible = None;
    }

    fn sort(&mut self, index: usize) {
        self.order = match self.order {
            Some((i, descending)) if i == index => (!descending).then_some((index, true)),
            _ => Some((index, false)),
        };
        self.invalidate();
    }

    fn bind(&mut self, t: &Table) {
        if self.columns != t.columns {
            *self = Self {
                columns: t.columns,
                ..Self::default()
            };
        }
    }

    pub(super) fn project(&mut self, t: &Table) -> &[usize] {
        self.bind(t);
        self.visible.get_or_insert_with(|| {
            let filter = self.query.to_lowercase();
            let terms: Vec<_> = filter.split_whitespace().collect();
            let mut rows: Vec<_> = (0..t.rows.len())
                .filter(|&i| {
                    if terms.is_empty() {
                        return true;
                    }
                    let text = t.rows[i].cells.join(" ").to_lowercase();
                    terms.iter().all(|term| text.contains(term))
                })
                .collect();
            if let Some((col, descending)) = self.order {
                rows.sort_by(|&a, &b| {
                    let value = |i: usize| t.rows[i].cells[col].as_str();
                    let cmp = natural_cmp(value(a), value(b));
                    if descending { cmp.reverse() } else { cmp }
                });
            }
            rows
        })
    }

    fn filter(&mut self, ui: &mut Ui, t: &Table) -> bool {
        ui.horizontal_wrapped(|ui| {
            let mut search = egui::TextEdit::singleline(&mut self.query)
                .desired_width(ui.available_width().clamp(80., 214.))
                .hint_text("Filter rows  ·  Ctrl+F")
                .char_limit(96)
                .show(ui);
            if ui.is_enabled()
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F))
            {
                clip_ui::ui_ext::focus_text(ui.ctx(), &mut search, self.query.chars().count());
            }
            if search.response.changed() {
                self.invalidate();
            }
            let button = |ui: &Ui, label: &str| ButtonRole::Secondary.for_ui(ui, label).compact();
            if ui
                .add_enabled(!self.query.is_empty(), button(ui, "Clear"))
                .clicked()
            {
                self.query.clear();
                self.invalidate();
            }
            if ui
                .add(button(ui, "Copy CSV"))
                .on_hover_text("Copy the full report in its original order")
                .clicked()
            {
                ui.ctx().copy_text(t.csv());
            }
            let reset = self.visible.is_none();
            let count = self.project(t).len();
            match t.rows.len() {
                total if total != count => ui.weak(format!("{count} of {total} rows")),
                1 => ui.weak("1 row"),
                n => ui.weak(format!("{n} rows")),
            };
            reset
        })
        .inner
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        m: &Model,
        t: &Table,
        trace: &HashSet<Endpoint>,
        probe: Option<usize>,
    ) -> Option<usize> {
        self.bind(t);
        let reset = if probe.is_none() {
            self.filter(ui, t)
        } else {
            self.visible.is_none()
        };
        if self.project(t).is_empty() {
            if !t.rows.is_empty() {
                ui.weak("No matching rows. Clear the filter or try fewer words.");
            }
            return None;
        }
        let scroll = if self.follow != probe || reset {
            self.follow = probe;
            probe
                .and_then(|n| self.project(t).iter().position(|&k| k == n))
                .or(Some(0))
        } else {
            None
        };
        let order = self.order;
        let rows = self.project(t);
        let mut sort = None;
        let mut picked = None;
        ScrollArea::horizontal()
            .id_salt(("sheet", t.columns))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let colors = WorkbenchColors::from_palette(palette_for_ui(ui));
                let mut table = columns(ui, t);
                if let Some(row) = scroll {
                    table = table.scroll_to_row(row, None);
                }
                table
                    .header(30., |mut header| {
                        sort = headings(&mut header, t, order);
                    })
                    .body(|body| {
                        body.rows(34., rows.len(), |mut row| {
                            let i = rows[row.index()];
                            let value = &t.rows[i];
                            row.set_selected(
                                probe.map_or_else(|| trace.contains(&value.target), |j| j == i),
                            );
                            for (&column, s) in t.columns.iter().zip(&value.cells) {
                                let (_, response) =
                                    row.col(|ui| cell(ui, m, &colors, value, column, s));
                                if !s.is_empty() {
                                    response.on_hover_text(s);
                                }
                            }
                            if row.response().clicked() {
                                picked = Some(i);
                            }
                        });
                    });
            });
        if let Some(col) = sort {
            self.sort(col);
            ui.ctx().request_repaint();
        }
        picked
    }
}

fn headings(
    header: &mut egui_extras::TableRow<'_, '_>,
    t: &Table,
    order: Option<(usize, bool)>,
) -> Option<usize> {
    let mut clicked = None;
    for (i, &column) in t.columns.iter().enumerate() {
        let arrow = match order {
            Some((c, true)) if c == i => "  ↓",
            Some((c, false)) if c == i => "  ↑",
            _ => "",
        };
        let (_, response) = header.col(|ui| {
            ui.add(
                egui::Label::new(RichText::new(format!("{column}{arrow}")).strong())
                    .truncate()
                    .selectable(false),
            );
        });
        if response
            .on_hover_text(format!(
                "Sort by {column} · ascending, descending, original order"
            ))
            .clicked()
        {
            clicked = Some(i);
        }
    }

    clicked
}

fn width(column: &str) -> (f32, bool) {
    match column {
        "Qty" | "AWG" => (58., false),
        "Strip mm" | "Extra mm" | "Run mm" | "Cut mm" | "Pieces" => (83., false),
        "Finding" | "Marking" | "Description" => (285., true),
        "Terminations" | "Notes" => (200., true),
        "Probe A" | "Probe B" => (130., true),
        "Manufacturer" | "Part no." | "Used at" => (144., false),
        "Conductor" | "Signal" | "Identifier" | "Location" | "Test" => (126., false),
        _ => (100., false),
    }
}

fn columns<'a>(ui: &'a mut Ui, t: &Table) -> TableBuilder<'a> {
    let min = t
        .columns
        .iter()
        .map(|col| width(col).0 + ui.spacing().item_spacing.x)
        .sum::<f32>()
        + 12.;
    ui.set_width(ui.available_width().max(min));
    let mut table = TableBuilder::new(ui)
        .id_salt(t.columns)
        .striped(true)
        .resizable(true)
        .sense(Sense::click())
        .auto_shrink([false, false])
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
    for &c in t.columns {
        let (w, stretch) = width(c);
        let column = if stretch {
            Column::remainder().resizable(false).at_least(76.)
        } else {
            Column::initial(w).at_least(48.)
        };
        table = table.column(column.clip(true));
    }
    table
}

fn cell(ui: &mut Ui, m: &Model, colors: &WorkbenchColors, row: &Row, column: &str, s: &str) {
    if column == "Color"
        && let Ok(bands) = wireviz::colors::bands(s)
    {
        let (_, rect) = ui.allocate_space(vec2(22., 14.));
        swatch(ui.painter(), rect, &bands, colors.text_secondary);
    }
    if column == "Description"
        && let Endpoint::Connector(i) = row.target
    {
        let connector = &m.editable.harness().connectors[i];
        let item = &m.build.items[&connector.name];
        if let Some(def) = item.definition()
            && item.description(connector) == s
        {
            let (_, rect) = ui.allocate_space(vec2(42., 29.));
            faces::thumbnail(ui, rect, def, item.gender());
        }
    }
    let text = match (column, s) {
        (_, "") => RichText::new("—").weak(),
        ("Level", "Error") | ("Result", "Fail") => RichText::new(s).strong().color(colors.danger),
        ("Level", "Check") => RichText::new(s).color(colors.warning),
        ("Result", "Pass") => RichText::new(s).strong().color(colors.success),
        ("Result", "Pending") => RichText::new(s).weak(),
        ("Cut mm" | "Conductor" | "Identifier" | "Qty", _) => RichText::new(s).strong(),
        _ => RichText::new(s),
    };
    // The table selects a contrasting foreground for highlighted rows.
    // Explicit severity colors and bold text otherwise override it.
    let text = match ui.visuals().override_text_color {
        Some(fg) => text.color(fg),
        None => text,
    };
    ui.add(egui::Label::new(text).truncate().selectable(false));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wiring() -> Table {
        let row = |i, color: &str| Row {
            target: clip_harness::report::core(0, i),
            cells: vec![format!("W1 · {i}"), color.into(), "Signal".into()],
        };
        Table {
            columns: &["Conductor", "Color", "Signal"],
            rows: vec![row(10, "BU"), row(3, "RD"), row(2, "BU")],
        }
    }

    #[test]
    fn sorting_uses_terminal_numbers_and_filtering_preserves_source_identity() {
        let t = wiring();
        let initial = t.csv();
        let mut sheet = Sheet::default();
        assert_eq!(sheet.project(&t), [0, 1, 2]);
        sheet.sort(0);
        assert_eq!(sheet.project(&t), [2, 1, 0]);
        sheet.sort(0);
        assert_eq!(sheet.project(&t), [0, 1, 2]);
        sheet.sort(0);
        assert!(sheet.order.is_none());
        sheet.query = "signal  BU  w1".into();
        sheet.invalidate();
        assert_eq!(sheet.project(&t), [0, 2]);
        sheet.sort(0);
        let source = sheet.project(&t)[0];
        assert_eq!(t.rows[source].target, clip_harness::report::core(0, 2));
        assert_eq!(t.csv(), initial);
    }

    #[test]
    fn refresh_after_an_edit_rebuilds_the_filtered_projection() {
        let mut t = wiring();
        let mut sheet = Sheet {
            columns: t.columns,
            query: "BU".into(),
            ..Sheet::default()
        };
        assert_eq!(sheet.project(&t), [0, 2]);
        t.rows.remove(0);
        sheet.invalidate();
        assert_eq!(sheet.project(&t), [1]);
        sheet.sort(1);
        sheet.query = "rd".into();
        assert_eq!(sheet.project(&t), [0]);
    }
}
