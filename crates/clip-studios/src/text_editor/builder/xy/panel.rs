use super::*;
use clip_ui::buttons::ButtonRole::{Destructive, Secondary};

impl Surface for Chart {
    fn cancel(&mut self) {
        self.drag = None;
    }
    fn selected(&self) -> Option<Pick> {
        Some(Pick::Port(self.selected.into()))
    }

    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        if let Some(key) = view.field_focus.take() {
            self.select(key.node, key.row.unwrap_or(0));
        }
        ui.add_space(6.);
        let mut edit = self.header(ui, s, p, view);
        self.legend(ui, p);
        ui.add_space(3.);
        edit = self.plot(ui, s, p, view).or(edit);
        if self.complete() {
            ui.small("Drag a marker or bar to change a value · Hold Shift for decimals");
        } else {
            ui.small("Column tools need one value per category in every series. Use Source to complete the rows.");
        }
        edit
    }

    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let active = self.selected;
        let mut focus = active;
        let mut edit = self.number_field(ui, panel);
        ui.separator();
        edit = self.plot_options(ui, panel, &mut focus).or(edit);
        ui.separator();
        edit = self.categories(ui, panel, &mut focus).or(edit);
        if edit.is_some() {
            panel.view.field_focus = Some(focus.into());
        }
        self.range(ui, panel).or(edit)
    }
}

impl Chart {
    fn header(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        let mut edit = None;
        let mut focus = self.selected;
        ui.horizontal_wrapped(|ui| {
            edit = self.title.show(ui, s, p, 22);
            let next = if self.horizontal {
                "Vertical"
            } else {
                "Horizontal"
            };
            if ui
                .add(Secondary.button(next, p).compact())
                .on_hover_text("Turn the chart")
                .clicked()
            {
                edit = Some(self.turn(s));
            }
            field(ui, &mut self.draft.next, "New name", 132.);
            let valid = caption(&self.draft.next);
            let room = self.series.len() < MAX_SERIES && (valid || self.draft.next.is_empty());
            for (name, kind) in [("+ Bars", Kind::Bar), ("+ Line", Kind::Line)] {
                if ui
                    .add_enabled(room, Secondary.button(name, p).compact())
                    .on_hover_text("Add a series with its values halfway up the scale")
                    .clicked()
                {
                    edit = Some(self.add_plot(s, kind));
                    focus = Cell {
                        row: self.series.len(),
                        col: 0,
                    };
                }
            }
            let (label, ready) = if self.names.is_some() {
                ("+ Category", valid)
            } else {
                ("+ Column", true)
            };
            let add = ready && self.categories.len() < MAX_POINTS && self.complete();
            if ui
                .add_enabled(add, Secondary.button(label, p).compact())
                .on_hover_text("Append a column with the selected values")
                .on_disabled_hover_text("Enter a category name and complete the data rows first")
                .clicked()
            {
                edit = Some(self.append(s));
                focus.col = self.categories.len();
            }
        });
        if edit.is_some() {
            view.field_focus = Some(focus.into());
        }
        edit
    }

    fn legend(&mut self, ui: &mut Ui, p: &AppPalette) {
        let mut chosen = None;
        ui.horizontal_wrapped(|ui| {
            for (i, row) in self.series.iter().enumerate() {
                let symbol = if row.kind == Kind::Bar { "▮" } else { "●" };
                ui.colored_label(drawing::series(p, i), symbol);
                if ui
                    .selectable_label(self.selected.row == i, short(&row.heading(i), 20))
                    .clicked()
                {
                    chosen = Some(i);
                }
            }
            if !self.value_title.is_empty() {
                ui.weak(short(&self.value_title, 20));
            }
        });
        if let Some(i) = chosen {
            self.select(i, self.selected.col);
        }
    }

    fn number_field(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let cell = self.selected;
        let row = &self.series[cell.row];
        let mut change = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(short(&row.heading(cell.row), 15));
            ui.label(short(&self.categories[cell.col], 13));
            panel.line(ui, row.numbers[cell.col].clone());
        });
        let edit = ui
            .horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        cell.col > 0,
                        Secondary.button("Prev", panel.palette).compact(),
                    )
                    .clicked()
                {
                    change = Some(cell.col - 1);
                }
                let entry = ui.add(
                    egui::TextEdit::singleline(&mut self.draft.amount)
                        .desired_width(79.)
                        .hint_text("Value")
                        .char_limit(24),
                );
                let number = value(&self.draft.amount).filter(|v| *v != row.values[cell.col]);
                let set = action(ui, panel.palette, "Set", number.is_some())
                    || entry.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui
                    .add_enabled(
                        cell.col + 1 < row.values.len(),
                        Secondary.button("Next", panel.palette).compact(),
                    )
                    .clicked()
                {
                    change = Some(cell.col + 1);
                }
                number.filter(|_| set)
            })
            .inner;
        if let Some(col) = change {
            self.select(cell.row, col);
        }
        edit.map(|v| self.edit(panel.source, cell, v))
    }

    fn plot_options(
        &mut self,
        ui: &mut Ui,
        panel: &Inspector<'_>,
        focus: &mut Cell,
    ) -> Option<String> {
        let i = self.selected.row;
        let row = &self.series[i];
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Series");
            for (label, kind) in [("Bars", Kind::Bar), ("Line", Kind::Line)] {
                let enabled = kind == Kind::Line || row.labels.is_empty();
                if ui
                    .add_enabled(
                        enabled,
                        clip_ui::buttons::selection_button(
                            None,
                            label,
                            row.kind == kind,
                            panel.palette,
                        ),
                    )
                    .on_disabled_hover_text("A bar series cannot display point labels.")
                    .clicked()
                    && row.kind != kind
                {
                    edit = Some(row.kind_edit(panel.source, kind));
                }
            }
            if self.series.len() > 1
                && ui
                    .add(Destructive.button("Remove", panel.palette).compact())
                    .clicked()
            {
                focus.row = i.saturating_sub(1);
                edit = Some(replace(panel.source, row.line.clone(), ""));
            }
        });
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut self.draft.series, "Series name", 150.);
            let name = self.draft.series.trim();
            if action(
                ui,
                panel.palette,
                "Rename",
                caption(name) && name != row.name,
            ) {
                edit = Some(row.rename(panel.source, name));
            }
        });
        edit
    }

    fn categories(
        &mut self,
        ui: &mut Ui,
        panel: &Inspector<'_>,
        focus: &mut Cell,
    ) -> Option<String> {
        let mut edit = None;
        let i = self.selected.col;
        let n = self.categories.len();
        if let Some(names) = &self.names {
            ui.horizontal_wrapped(|ui| {
                ui.strong(if self.category_title.is_empty() {
                    "Category".into()
                } else {
                    short(&self.category_title, 18)
                });
                field(ui, &mut self.draft.category, "Name", 115.);
                let name = self.draft.category.trim();
                if action(
                    ui,
                    panel.palette,
                    "Rename",
                    caption(name) && name != self.categories[i],
                ) {
                    edit = Some(replace(
                        panel.source,
                        names[i].clone(),
                        &format!("\"{name}\""),
                    ));
                }
            });
        }
        if !self.complete() {
            return edit;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Column {} / {n}", i + 1));
            for (label, j) in [
                ("Earlier", i.checked_sub(1)),
                ("Later", (i + 1 < n).then_some(i + 1)),
            ] {
                if let Some(j) = j
                    && ui
                        .add(Secondary.button(label, panel.palette).compact())
                        .clicked()
                {
                    focus.col = j;
                    edit = Some(self.column(panel.source, Some(j)));
                }
            }
            if n > 1
                && ui
                    .add(Destructive.button("Delete", panel.palette).compact())
                    .on_hover_text("Delete this column from every series")
                    .clicked()
            {
                focus.col = i.saturating_sub(1);
                edit = Some(self.column(panel.source, None));
            }
        });
        edit
    }

    fn range(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let range = self.y_range.clone()?;
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label("Y limits");
            field(ui, &mut self.draft.min, "Min", 54.);
            field(ui, &mut self.draft.max, "Max", 54.);
            let endpoints = value(&self.draft.min)
                .zip(value(&self.draft.max))
                .filter(|(a, b)| a < b);
            if action(ui, panel.palette, "Apply", endpoints.is_some()) {
                let (a, b) = endpoints?;
                panel.view.field_focus = Some(self.selected.into());
                return Some(replace(panel.source, range, &format!("{a} --> {b}")));
            }
            None
        })
        .inner
    }
}
