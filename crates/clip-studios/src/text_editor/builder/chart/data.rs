use super::super::numbers::{Extent, compact_number};
use super::*;
use clip_ui::icons::Icon;
use egui_extras::{Column, TableBuilder};

impl Sheet<'_> {
    pub(super) fn data(
        &self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        at: &mut Cursor,
        tools: &mut Tools,
    ) -> Option<String> {
        let rows = self.editable_rows(ui)?;
        at.row = at.row.min(rows.len() - 1);
        let count = self
            .layer
            .fields
            .iter()
            .take_while(|f| f.kind != Kind::Computed)
            .count();
        at.column = at.column.min(count.saturating_sub(1));
        let series = &self.layer.numeric;
        at.series = at.series.min(series.len().saturating_sub(1));
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Inline data · {}", rows.len()));
            if self.layer.plot.is_some() {
                choice(ui, &mut at.bars, false, "Points");
                if choice(ui, &mut at.bars, true, "Columns").changed() {
                    tools.last_row = None;
                    if let Some(i) = series.iter().position(|&col| col == at.column) {
                        at.series = i;
                    }
                }
                if !at.bars {
                    ui.small("Drag a point   ·   Double-click empty space to copy a row");
                }
            } else {
                self.series_controls(ui, at);
            }
        });
        let mut edit = if let Some(plot) = &self.layer.plot
            && !at.bars
        {
            plot.show(ui, p, self, s, at, &mut tools.point)
        } else if !series.is_empty() {
            if self.layer.plot.is_some() {
                ui.horizontal_wrapped(|ui| self.series_controls(ui, at));
            }
            self.bars(ui, s, p, at, tools)
        } else {
            None
        };
        if count > 0 {
            edit = self.cell(ui, s, p, at, tools).or(edit);
            self.table(ui, s, at, count, tools);
        }
        edit = self.row_controls(ui, s, p, at).or(edit);
        if count < rows[0].props().len() {
            ui.small("Showing consistent columns from the first 24 fields");
        }
        ui.add_space(5.);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut tools.new_field, "Column name", 154.);
            choice(ui, &mut tools.text, false, "Number");
            choice(ui, &mut tools.text, true, "Text");
            let name = tools.new_field.trim();
            if action(ui, p, "Add column", self.column_available(name)) {
                edit = self.add_column(s, name, tools.text);
            }
        });
        edit
    }

    fn editable_rows(&self, ui: &mut Ui) -> Option<&[Node]> {
        let rows = self.rows();
        if self.layer.linked {
            ui.label("This layer uses linked data.");
            ui.small("Use Build to assign declared fields. To edit rows here, put the records in data.values in Source.");
        } else if rows.is_empty() || rows.len() > MAX_ROWS || !rows.iter().all(Node::object) {
            ui.label(format!(
                "Use 1–{MAX_ROWS} inline records to edit data here."
            ));
            ui.small("Source retains every row.");
        } else {
            return Some(rows);
        }
        None
    }

    fn series_controls(&self, ui: &mut Ui, at: &mut Cursor) {
        let series = &self.layer.numeric;
        let label = |i: usize| short(&self.layer.fields[series[i]].name, 16);
        if series.len() > 5 {
            egui::ComboBox::from_id_salt("column_series")
                .selected_text(label(at.series))
                .show_ui(ui, |ui| {
                    for (i, &k) in series.iter().enumerate() {
                        if ui.selectable_value(&mut at.series, i, label(i)).changed() {
                            at.column = k;
                        }
                    }
                });
        } else {
            for (i, &k) in series.iter().enumerate() {
                if choice(ui, &mut at.series, i, label(i)).changed() {
                    at.column = k;
                }
            }
        }
        if !series.is_empty() {
            ui.small("Drag a bar to change its value");
        }
    }

    fn row_controls(
        &self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        at: &mut Cursor,
    ) -> Option<String> {
        use ButtonRole::{Destructive, Secondary};
        let rows = self.rows();
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            let selected = &rows[at.row];
            let button = |role: ButtonRole, icon, label| {
                role.button_with_icon(Some(icon), label, p).compact()
            };
            if ui
                .add_enabled(
                    rows.len() < MAX_ROWS,
                    button(Secondary, Icon::Copy, "Duplicate row"),
                )
                .clicked()
            {
                edit = self.insert_row(s, at.row, selected.raw(s));
                at.after_edit(self.layer, Destination::Row(at.row + 1));
            }
            for (icon, label, to) in [
                (Icon::ArrowUp, "Up", at.row.checked_sub(1)),
                (Icon::ArrowDown, "Down", Some(at.row + 1)),
            ] {
                let target = to.filter(|&i| i < rows.len());
                if ui
                    .add_enabled(target.is_some(), button(Secondary, icon, label))
                    .clicked()
                    && let Some(i) = target
                {
                    edit = Some(swap(s, [selected.span.clone(), rows[i].span.clone()]));
                    at.after_edit(self.layer, Destination::Row(i));
                }
            }
            if ui
                .add_enabled(
                    rows.len() > 1,
                    button(Destructive, Icon::Trash, "Remove row"),
                )
                .clicked()
            {
                edit = self.remove_row(s, at.row);
            }
        });
        edit
    }

    pub(super) fn row_label(&self, index: usize) -> String {
        self.layer
            .fields
            .iter()
            .find(|f| f.kind == Kind::Text)
            .and_then(|f| self.rows().get(index)?.text(&f.name))
            .filter(|name| !name.trim().is_empty())
            .map_or_else(|| format!("#{}", index + 1), |name| short(name, 18))
    }

    pub(super) fn insert_row(&self, s: &str, index: usize, raw: &str) -> Option<String> {
        if self.rows().len() >= MAX_ROWS {
            return None;
        }
        let insert = self.rows().get(index)?.span.end;
        let separator = self.row_separator(s);
        Some(replace(s, insert..insert, &format!("{separator}{raw}")))
    }

    fn row_separator<'s>(&self, s: &'s str) -> &'s str {
        let rows = self.rows();
        if let Some(second) = rows.get(1) {
            &s[rows[0].span.end..second.span.start]
        } else {
            ", "
        }
    }

    fn column_available(&self, name: &str) -> bool {
        !name.is_empty()
            && !name.contains(['[', ']', '.', '\\'])
            && !self.layer.fields.iter().any(|f| f.name == name)
            && self
                .rows()
                .iter()
                .all(|r| r.get(name).is_none() && r.props().len() < 24)
    }

    pub(super) fn add_column(&self, s: &str, name: &str, text: bool) -> Option<String> {
        if !self.column_available(name) {
            return None;
        }
        let raw = if text { "\"\"" } else { "0" };
        let edits = self
            .rows()
            .iter()
            .map(|r| r.set(s, name, raw))
            .collect::<Option<Vec<_>>>()?;
        Some(patches(s, edits))
    }

    pub(super) fn remove_row(&self, s: &str, i: usize) -> Option<String> {
        (self.rows().len() > 1).then_some(())?;
        Some(patches(s, vec![self.values?.remove_index(i)?]))
    }

    fn cell(
        &self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        at: &Cursor,
        tools: &mut Tools,
    ) -> Option<String> {
        let column = &self.layer.fields[at.column];
        let node = self.rows()[at.row].get(&column.name)?;
        if tools
            .cell
            .as_ref()
            .is_none_or(|(r, c, _)| *r != at.row || *c != at.column)
        {
            tools.cell = Some((at.row, at.column, shown(s, node).to_owned()));
        }
        let (_, _, value) = tools.cell.as_mut()?;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!(
                "Row {}  ·  {}",
                at.row + 1,
                short(&column.name, 18)
            ));
            let enter = text_field(ui, value, "Value", &mut tools.cell_focus, 154., 4096);
            let next = literal(value, column.kind);
            let valid = value != shown(s, node) && next.is_some();
            if action(ui, p, "Apply", valid) || enter && valid {
                return Some(replace(s, node.span.clone(), &next?));
            }
            if next.is_none() {
                ui.small(if column.kind == Kind::Bool {
                    "Use true or false"
                } else {
                    "Enter a JSON number"
                });
            }
            None
        })
        .inner
    }

    fn table(&self, ui: &mut Ui, s: &str, at: &mut Cursor, count: usize, tools: &mut Tools) {
        let cols = &self.layer.fields[..count];
        let w = ((ui.available_width() - 64.) / count as f32).clamp(88., 176.);
        egui::ScrollArea::horizontal()
            .id_salt("records")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().interact_size.y = 24.;
                let mut table = TableBuilder::new(ui)
                    .id_salt(("chart_rows", at.layer))
                    .striped(true)
                    .max_scroll_height(146.)
                    .min_scrolled_height(48.)
                    .cell_margin(2)
                    .auto_shrink([false, true])
                    .column(Column::exact(42.))
                    .columns(Column::exact(w).clip(true), count);
                if tools.last_row != Some(at.row) {
                    table = table.scroll_to_row(at.row, None);
                    tools.last_row = Some(at.row);
                }
                table
                    .header(26., |mut head| {
                        head.col(|ui| {
                            ui.small("Row");
                        });
                        for f in cols {
                            head.col(|ui| {
                                ui.add_sized(
                                    ui.available_size(),
                                    egui::Label::new(egui::RichText::new(&f.name).strong())
                                        .halign(egui::Align::Center)
                                        .truncate(),
                                )
                                .on_hover_text(&f.name);
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(25., self.rows().len(), |mut row| {
                            let i = row.index();
                            row.col(|ui| {
                                if ui
                                    .selectable_label(at.row == i, (i + 1).to_string())
                                    .clicked()
                                {
                                    at.row = i;
                                }
                            });
                            for (col, f) in cols.iter().enumerate() {
                                row.col(|ui| {
                                    let Some(cell) = self.rows()[i].get(&f.name) else {
                                        return;
                                    };
                                    if at.row == i {
                                        ui.painter().rect_filled(
                                            ui.max_rect(),
                                            0.,
                                            ui.visuals().selection.bg_fill.gamma_multiply(0.15),
                                        );
                                    }
                                    let label = shown(s, cell);
                                    let active = at.row == i && at.column == col;
                                    let r = ui
                                        .add_sized(
                                            ui.available_size(),
                                            egui::Button::selectable(active, short(label, 22))
                                                .truncate(),
                                        )
                                        .on_hover_text(format!(
                                            "{}   ·   Double-click to edit",
                                            short(label, 96)
                                        ));
                                    if r.clicked() {
                                        at.row = i;
                                        at.column = col;
                                        tools.cell_focus = r.double_clicked();
                                        if let Some(series) =
                                            self.layer.numeric.iter().position(|&k| k == col)
                                        {
                                            at.series = series;
                                        }
                                    }
                                });
                            }
                        });
                    });
            });
    }

    fn bars(
        &self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        at: &mut Cursor,
        tools: &mut Tools,
    ) -> Option<String> {
        let col = self.layer.numeric[at.series];
        let field = &self.layer.fields[col].name;
        let cells = self
            .rows()
            .iter()
            .map(|row| row.get(field))
            .collect::<Option<Vec<_>>>()?;
        let values = cells
            .iter()
            .map(|v| v.number())
            .collect::<Option<Vec<_>>>()?;
        let range = Extent::for_bars(&values)?;
        let mut edit = None;
        egui::ScrollArea::horizontal()
            .id_salt("bars")
            .show(ui, |ui| {
                let w = (ui.available_width() / values.len() as f32).clamp(44., 108.);
                let (r, response) = ui.allocate_exact_size(
                    vec2(w * values.len() as f32, 145.),
                    Sense::click_and_drag(),
                );
                let accent = crate::hex_to_c32(&p.harmonies.base);
                let fg = ui.visuals().text_color();
                let paint = ui.painter_at(r);
                let chart = r.shrink2(vec2(0., 22.));
                let y = |v: f64| chart.bottom() - range.fraction(v) * chart.height();
                if let Some((i, value)) = tools.drag_value(ui, &response, at, &values, &range, col)
                {
                    edit = Some(replace(s, cells[i].span.clone(), &value.to_string()));
                }
                paint.line_segment(
                    [pos2(r.left(), y(0.)), pos2(r.right(), y(0.))],
                    Stroke::new(1., fg),
                );
                let slot = |i: usize| {
                    Rect::from_min_size(r.min + vec2(w * i as f32, 0.), vec2(w, r.height()))
                };
                if tools.last_row != Some(at.row) {
                    ui.scroll_to_rect(slot(at.row), None);
                }
                for (i, &v) in values.iter().enumerate() {
                    let rect = slot(i);
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    let value = tools.drag.filter(|(k, _)| *k == i).map_or(v, |(_, v)| v);
                    let x = rect.center().x;
                    paint.rect_filled(
                        Rect::from_two_pos(pos2(x - w * 0.34, y(0.)), pos2(x + w * 0.34, y(value))),
                        3.,
                        if i == at.row {
                            accent
                        } else {
                            accent.gamma_multiply(0.55)
                        },
                    );
                    paint.text(
                        pos2(x, y(value) - if value >= 0. { 10. } else { -10. }),
                        Align2::CENTER_CENTER,
                        compact_number(value, w),
                        FontId::monospace(12.),
                        fg,
                    );
                    let mut label = self.row_label(i);
                    if label.chars().count() > (w / 7.) as usize - 1 {
                        label = format!("#{}", i + 1);
                    }
                    paint.text(
                        pos2(x, r.bottom() - 7.),
                        Align2::CENTER_CENTER,
                        label,
                        FontId::monospace(11.),
                        fg,
                    );
                }
            });
        edit
    }
}

fn shown<'a>(s: &'a str, node: &'a Node) -> &'a str {
    node.string().unwrap_or_else(|| node.raw(s))
}

fn literal(value: &str, kind: Kind) -> Option<String> {
    match kind {
        Kind::Text => Some(quote(value)),
        Kind::Number => value
            .parse::<serde_json::Number>()
            .ok()
            .map(|_| value.into()),
        Kind::Bool if matches!(value, "true" | "false") => Some(value.into()),
        _ => None,
    }
}

impl Tools {
    fn drag_value(
        &mut self,
        ui: &Ui,
        r: &egui::Response,
        at: &mut Cursor,
        values: &[f64],
        range: &Extent,
        col: usize,
    ) -> Option<(usize, f64)> {
        let row = |pt: egui::Pos2| {
            (((pt.x - r.rect.left()) / r.rect.width() * values.len() as f32) as usize)
                .min(values.len() - 1)
        };
        if r.clicked()
            && let Some(pt) = r.interact_pointer_pos()
        {
            at.row = row(pt);
            at.column = col;
        }
        if r.drag_started_by(egui::PointerButton::Primary)
            && let Some(origin) = r.ctx.input(|i| i.pointer.press_origin())
        {
            at.row = row(origin);
            at.column = col;
            self.drag = Some((at.row, values[at.row]));
        }
        if r.ctx.input(|i| i.key_pressed(egui::Key::Escape)) || !r.dragged() && !r.drag_stopped() {
            self.drag = None;
        }
        let (_, value) = self.drag.as_mut()?;
        let plot = r.rect.shrink2(vec2(0., 22.));
        let pt = clip_ui::ui_ext::drag_position(ui, r)?;
        *value = range.value((plot.bottom() - pt.y) / plot.height());
        if !r.drag_stopped() {
            return None;
        }
        let (i, value) = self.drag.take()?;
        (value.is_finite() && value != values[i]).then_some((i, value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_handles_can_represent_zero_small_and_negative_samples() {
        for sample in [0., -25.5, 0.00003, -0.000053] {
            let extent = Extent::for_bars(&[sample, 0.]).unwrap();
            assert_eq!(extent.value(extent.fraction(sample)), sample);
            assert_eq!(extent.value(extent.fraction(0.)), 0.);
        }
        assert!(Extent::for_bars(&[f64::MAX]).is_none());
    }
}
