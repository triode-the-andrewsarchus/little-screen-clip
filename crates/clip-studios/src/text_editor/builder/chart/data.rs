use super::*;
use clip_ui::icons::Icon;

impl Sheet<'_> {
    pub(super) fn data(
        &self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        at: &mut Cursor,
        tools: &mut Tools,
    ) -> Option<String> {
        let rows = self.rows();
        if rows.is_empty() || rows.len() > 128 || !rows.iter().all(Node::object) {
            ui.label("Use 1–128 inline records to edit data here.");
            ui.small("No external dataset is downloaded. Source retains every row.");
            return None;
        }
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
            for (i, &k) in series.iter().enumerate() {
                if choice(ui, &mut at.series, i, short(&self.layer.fields[k].name, 16)).changed() {
                    at.column = k;
                }
            }
            if !series.is_empty() {
                ui.small("Drag a bar to change its value");
            }
        });
        let mut edit = if series.is_empty() {
            None
        } else {
            self.bars(ui, s, p, at, tools)
        };
        if count > 0 {
            edit = self.cell(ui, s, p, at, tools).or(edit);
            self.table(ui, s, at, count);
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    rows.len() < 128,
                    ButtonRole::Secondary
                        .button_with_icon(Some(Icon::Copy), "Duplicate row", p)
                        .compact(),
                )
                .clicked()
            {
                let row = &rows[at.row];
                let insert = row.span.end;
                let separator = self.row_separator(s);
                edit = Some(replace(
                    s,
                    insert..insert,
                    &format!("{separator}{}", row.raw(s)),
                ));
                at.row += 1;
            }
            if ui
                .add_enabled(
                    rows.len() > 1,
                    ButtonRole::Destructive
                        .button_with_icon(Some(Icon::Trash), "Remove row", p)
                        .compact(),
                )
                .clicked()
            {
                edit = self.remove_row(s, at.row);
            }
            if count < rows[0].props().len() {
                ui.small("Showing consistent columns from the first 24 fields");
            }
        });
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
            let r = ui.add(
                egui::TextEdit::singleline(value)
                    .desired_width(154.)
                    .id_salt("value"),
            );
            let next = literal(value, column.kind);
            let valid = next.as_ref().is_some_and(|raw| raw != node.raw(s));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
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

    fn table(&self, ui: &mut Ui, s: &str, at: &mut Cursor, count: usize) {
        let cols = &self.layer.fields[..count];
        let width = ((ui.available_width() - 64.) / count as f32 - 8.).clamp(85., 156.);
        egui::ScrollArea::both()
            .id_salt("records")
            .max_height(196.)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Grid::new("data")
                    .striped(true)
                    .spacing([6., 2.])
                    .show(ui, |ui| {
                        ui.small("Row");
                        for f in cols {
                            ui.add_sized(
                                [width, 24.],
                                egui::Label::new(egui::RichText::new(&f.name).strong()).truncate(),
                            )
                            .on_hover_text(&f.name);
                        }
                        ui.end_row();
                        for (i, row) in self.rows().iter().enumerate() {
                            if ui
                                .selectable_label(at.row == i, format!("{}", i + 1))
                                .clicked()
                            {
                                at.row = i
                            }
                            for (col, f) in cols.iter().enumerate() {
                                let Some(node) = row.get(&f.name) else {
                                    continue;
                                };
                                let label = shown(s, node);
                                let active = at.row == i && at.column == col;
                                if ui
                                    .add_sized(
                                        [width, 26.],
                                        egui::Button::selectable(active, short(label, 22))
                                            .truncate(),
                                    )
                                    .on_hover_text(label)
                                    .clicked()
                                {
                                    at.row = i;
                                    at.column = col;
                                    if let Some(series) =
                                        self.layer.numeric.iter().position(|&k| k == col)
                                    {
                                        at.series = series;
                                    }
                                }
                            }
                            ui.end_row();
                        }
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
                if let Some((i, value)) = tools.drag_value(&response, at, &values, &range, col) {
                    edit = Some(replace(s, cells[i].span.clone(), &value.to_string()));
                }
                paint.line_segment(
                    [pos2(r.left(), y(0.)), pos2(r.right(), y(0.))],
                    Stroke::new(1., fg),
                );
                for (i, &v) in values.iter().enumerate() {
                    let value = tools.drag.filter(|(k, _)| *k == i).map_or(v, |(_, v)| v);
                    let x = r.left() + w * (i as f32 + 0.5);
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
                    paint.text(
                        pos2(x, r.bottom() - 7.),
                        Align2::CENTER_CENTER,
                        format!("#{}", i + 1),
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

struct Extent {
    min: f64,
    span: f64,
    precision: f64,
}

impl Extent {
    fn for_bars(values: &[f64]) -> Option<Self> {
        let min = values.iter().copied().fold(0., f64::min) * 1.25;
        let max = values.iter().copied().fold(0., f64::max) * 1.25;
        let span = if min == max { 1. } else { max - min };
        let precision = if span < 1. {
            10f64.powf(2. - span.log10().floor())
        } else {
            100.
        };
        (span.is_finite() && precision.is_finite()).then_some(Self {
            min,
            span,
            precision,
        })
    }

    fn fraction(&self, v: f64) -> f32 {
        ((v - self.min) / self.span) as f32
    }

    fn value(&self, t: f32) -> f64 {
        let v = self.min + f64::from(t.clamp(0., 1.)) * self.span;
        (v * self.precision).round() / self.precision
    }
}

impl Tools {
    fn drag_value(
        &mut self,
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
        let pt = r.interact_pointer_pos()?;
        *value = range.value((plot.bottom() - pt.y) / plot.height());
        if !r.drag_stopped() {
            return None;
        }
        let (i, value) = self.drag.take()?;
        (value.is_finite() && value != values[i]).then_some((i, value))
    }
}

fn compact_number(value: f64, w: f32) -> String {
    let text = value.to_string();
    if text.len() as f32 * 7. > w - 2. {
        format!("{value:.1e}")
    } else {
        text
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
