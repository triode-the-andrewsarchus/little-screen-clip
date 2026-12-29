use super::*;
use crate::text_editor::FILLS;
use clip_ui::icons::Icon;
mod item;

fn tool(ui: &mut Ui, p: &AppPalette, name: &str) -> egui::Response {
    ui.add(ButtonRole::Secondary.button(name, p).compact())
}

impl Book {
    fn noun(&self) -> &'static str {
        match self.format {
            Format::Rackdiag => "Device",
            Format::Packetdiag => "Field",
            _ => "Box",
        }
    }
    fn name(&self, k: usize) -> String {
        let track = &self.tracks[k];
        if track.title.trim().is_empty() {
            format!("Rack {}", k + 1)
        } else {
            short(&track.title, 24)
        }
    }
    fn rack_select(&self, ui: &mut Ui, k: &mut usize) {
        if self.tracks.len() <= 1 {
            return;
        }
        egui::ComboBox::from_id_salt("rack")
            .selected_text(short(&self.name(*k), 15))
            .width(109.)
            .show_ui(ui, |ui| {
                for i in 0..self.tracks.len() {
                    ui.selectable_value(k, i, format!("{}   {}", i + 1, self.name(i)));
                }
            });
    }
}

impl Slots {
    fn start(&mut self, s: &str) {
        let track = self.form.place.track;
        let after = if let Some(Target::Item(i, _)) = self.selected {
            Some(self.book.items[i].place.end())
        } else {
            None
        };
        self.select(s, Some(Target::New));
        if self.book.stream() {
            self.form.place.first = after.unwrap_or_else(|| {
                self.book
                    .items
                    .iter()
                    .find(|i| i.series() || i.gap())
                    .map_or(self.book.extent(0), |i| i.place.first)
            });
        } else if let Some(p) = self.book.first_free(track, 1) {
            self.form.place = p;
        }
    }

    pub(super) fn toolbar(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<Draft> {
        ui.add_space(6.);
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(
                    ButtonRole::Primary
                        .button_with_icon(Some(Icon::Plus), self.book.noun(), p)
                        .compact(),
                )
                .clicked()
            {
                self.start(s);
            }
            if self.book.rack()
                && tool(ui, p, "Add rack")
                    .on_hover_text("Add an empty rack with the same height")
                    .clicked()
            {
                next = Some(self.book.add_rack(s, self.form.place.track));
                view.reset();
            }
            if let Source::Stream(stream) = &self.book.source {
                for (name, gap, help) in [
                    ("Bytes", false, "Append four editable bytes"),
                    ("Gap", true, "Append a labeled discontinuity"),
                ] {
                    if tool(ui, p, name).on_hover_text(help).clicked() {
                        next = Some(self.book.add_run(s, stream, gap));
                    }
                }
            }
            ui.separator();
            let label = if self.book.rack() {
                "Rack settings"
            } else {
                "Layout"
            };
            if ui
                .selectable_label(matches!(self.selected, Some(Target::Settings(_))), label)
                .clicked()
            {
                self.select(s, Some(Target::Settings(self.form.place.track)));
            }
            if ui
                .selectable_label(self.selected.is_none(), "Outline")
                .clicked()
            {
                self.select(s, None);
            }
            ui.separator();
            view.controls(ui, p)
        });
        ui.add_space(6.);
        next
    }
    pub(super) fn inspector(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<Draft> {
        if self.splitting.is_some() {
            return self.split_controls(ui, panel);
        }
        match self.selected {
            Some(Target::Settings(k)) => self.settings(ui, panel, k),
            Some(Target::Item(i, cell)) => self.properties_of(ui, panel, Some((i, cell))),
            Some(Target::New) => self.properties_of(ui, panel, None),
            None => {
                self.outline(ui, panel);
                None
            }
        }
    }
    fn outline(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) {
        let book = &self.book;
        let noun = if book.rack() { "device" } else { "field" };
        ui.horizontal_wrapped(|ui| {
            ui.strong(units(book.items.len(), noun));
            if book.rack() {
                ui.weak(units(book.tracks.len(), "rack"));
            } else {
                let occupied = book
                    .items
                    .iter()
                    .filter(|i| !i.gap())
                    .map(|i| i.place.size)
                    .sum();
                ui.weak(book.span_label(occupied));
            }
            if book.items.len() > 8 {
                field(ui, &mut self.query, "Find by name", 135.);
            }
        });
        let query = self.query.to_ascii_lowercase();
        let mut pick = None;
        let mut last = None;
        for (i, item) in book.items.iter().enumerate() {
            if !item.label.to_ascii_lowercase().contains(&query) {
                continue;
            }
            let k = item.place.track;
            if last != Some(k) {
                ui.separator();
                if book.rack()
                    && ui
                        .selectable_label(false, egui::RichText::new(book.name(k)).strong())
                        .clicked()
                {
                    pick = Some(Target::Settings(k));
                }
                last = Some(k);
            }
            ui.horizontal(|ui| {
                let color = Color32::from_hex(&item.fill).unwrap_or(ui.visuals().weak_text_color());
                ui.colored_label(color, "■");
                let label = egui::RichText::new(item.address(book.format))
                    .monospace()
                    .weak();
                ui.add_sized([62., 22.], egui::Label::new(label));
                let title = if item.label.is_empty() {
                    "Continuation"
                } else {
                    &item.label
                };
                if ui.selectable_label(false, short(title, 28)).clicked() {
                    pick = Some(Target::Item(i, 0))
                }
            });
        }
        if book.items.is_empty() {
            ui.weak("Click a free cell to place the first item.");
        }
        if let Some(t) = pick {
            self.select(panel.source, Some(t));
            self.reveal = true;
        }
    }
    fn settings(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, k: usize) -> Option<Draft> {
        let s = panel.source;
        let b = &self.book;
        let t = &b.tracks[k];
        let mut track = k;
        ui.horizontal_wrapped(|ui| {
            ui.strong(if b.rack() {
                "Rack properties"
            } else {
                "Row layout"
            });
            b.rack_select(ui, &mut track);
            if let Some(r) = t.count_span.clone() {
                panel.line(ui, r)
            }
        });
        if k != track {
            self.select(s, Some(Target::Settings(track)));
            return None;
        }
        let min = if b.rack() { b.extent(k).max(1) } else { 1 };
        if b.rack() {
            field(ui, &mut self.form.name, "Rack description", 220.);
        }
        let n = &mut self.form.place.size;
        ui.horizontal_wrapped(|ui| {
            ui.label(if b.rack() { "Height" } else { "Columns" });
            ui.add(egui::DragValue::new(n).range(min..=MAX_COLUMNS));
            let sizes = if b.rack() {
                [12, 24, 42, 48]
            } else {
                [8, 16, 32, 64]
            };
            for value in sizes.into_iter().filter(|&v| v >= min) {
                ui.selectable_value(n, value, value.to_string());
            }
        });
        let last = match &b.source {
            Source::Stream(stream) => stream.headers.is_some(),
            _ => t.reverse,
        };
        ui.checkbox(
            &mut self.form.reversed,
            match b.format {
                Format::Rackdiag => "Number from the top",
                Format::Packetdiag => "Count bits from the right",
                _ => "Draw column headers",
            },
        );
        let dirty = self.form.reversed != last || self.form.name != t.title || *n != t.count;
        if action(ui, panel.palette, "Apply layout", dirty) {
            return Some(b.settings(s, k, &self.form));
        }
        if b.rack() {
            return b.rack_options(ui, panel, k);
        }
        None
    }
}

impl Book {
    fn rack_options(&self, ui: &mut Ui, panel: &mut Inspector<'_>, k: usize) -> Option<Draft> {
        if self.extent(k) > 0 {
            ui.weak("Current and weight totals include only the values listed in this file.");
            return None;
        }
        ui.weak("The rendered preview includes this rack after the first device is added.");
        if self.tracks[k].owner > 0
            && self.tracks.len() > 1
            && tool(ui, panel.palette, "Remove empty rack").clicked()
        {
            panel.view.reset();
            return Some(self.remove_empty_rack(panel.source, k));
        }
        None
    }
}
