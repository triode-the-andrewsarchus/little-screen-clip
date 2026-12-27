use super::*;

impl Form {
    fn validate(&self, book: &Book, target: Option<(usize, usize)>) -> Change<()> {
        if let Some((i, n)) = target
            && let Some(field) = book.items[i].field()
        {
            if field.cells[n].numeric {
                let raw = self.name.trim().trim_start_matches("0x");
                let width = 2 * if field.series { 1 } else { self.place.size };
                if raw.len() > width || u64::from_str_radix(raw, 16).is_err() {
                    return Err("Enter hexadecimal digits that fit within this field.");
                }
            }
        } else if self.name.trim().is_empty() {
            return Err("Enter a name to place the field.");
        }
        Ok(())
    }

    fn address(&mut self, ui: &mut Ui, book: &Book) {
        let rack = book.rack();
        ui.horizontal_wrapped(|ui| {
            book.rack_select(ui, &mut self.place.track);
            let unit = usize::from(rack);
            let limit = book.limit(self.place.track);
            let mut n = self.place.first + unit;
            ui.label(if rack { "Start U" } else { "Start bit" });
            ui.add(egui::DragValue::new(&mut n).range(unit..=limit + unit - 1));
            self.place.first = n - unit;
            ui.label(if rack { "Height" } else { "Bits" });
            ui.add(
                egui::DragValue::new(&mut self.place.size)
                    .range(1..=limit)
                    .suffix(if rack { "U" } else { "" }),
            );
        });
    }
    fn byte_width(&mut self, ui: &mut Ui, book: &Book, new: bool) {
        if new {
            let at = &mut self.place.first;
            let text = |item: &Item| format!("Before  {}", short(&item.label, 22));
            let tail = book.extent(0);
            let before = book
                .items
                .iter()
                .find(|item| item.place.first == *at)
                .map_or_else(|| "End of diagram".into(), text);
            egui::ComboBox::from_id_salt("byte_insertion")
                .selected_text(before)
                .width(177.)
                .show_ui(ui, |ui| {
                    for item in &book.items {
                        ui.selectable_value(at, item.place.first, text(item));
                    }
                    ui.selectable_value(at, tail, "End of diagram");
                });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Span");
            ui.add(egui::DragValue::new(&mut self.place.size).range(1..=book.columns()));
            for n in [1, 2, 4, 8, 16]
                .into_iter()
                .filter(|n| *n <= book.columns())
            {
                ui.selectable_value(&mut self.place.size, n, n.to_string());
            }
        });
    }
    fn metrics(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Current");
            ui.add(
                egui::DragValue::new(&mut self.amps)
                    .range(0.0..=100_000.)
                    .clamp_existing_to_range(false)
                    .speed(0.1)
                    .suffix(" A"),
            );
            ui.label("Weight");
            ui.add(
                egui::DragValue::new(&mut self.kg)
                    .range(0.0..=100_000.)
                    .clamp_existing_to_range(false)
                    .speed(0.1)
                    .suffix(" kg"),
            );
        });
    }
}

impl Slots {
    pub(super) fn properties_of(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        target: Option<(usize, usize)>,
    ) -> Option<Draft> {
        let b = &self.book;
        let item = target.map(|(i, _)| &b.items[i]);
        let index = target.map_or(0, |(_, n)| n);
        let field_data = item.and_then(Item::field);
        let numeric = field_data.is_some_and(|f| f.cells[index].numeric);
        let series = item.is_some_and(Item::series);
        let gap = item.is_some_and(Item::gap);
        let noun = if series {
            "Byte"
        } else if gap {
            "Gap"
        } else {
            b.noun()
        };
        ui.horizontal_wrapped(|ui| {
            if let Some(part) = item {
                ui.strong(noun);
                if series {
                    ui.weak(format!(
                        "{} of {}    ·    {}",
                        index + 1,
                        part.place.size,
                        part.address(b.format)
                    ));
                } else if !gap {
                    ui.weak(part.address(b.format));
                }
                panel.line(ui, part.span.clone());
            } else {
                ui.strong(format!("New {}", noun.to_ascii_lowercase()));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(if numeric { "Hex" } else { "Name" });
            field(
                ui,
                &mut self.form.name,
                if numeric { "00" } else { "Display name" },
                195.,
            );
        });
        if b.stream() {
            if !series && !gap {
                self.form.byte_width(ui, b, item.is_none());
            }
        } else {
            self.form.address(ui, b)
        }
        if b.rack() {
            self.form.metrics(ui)
        }
        let fill_label = if series { "Run fill" } else { "Fill" };
        if let Some(value) = drawing::paint_picker(ui, fill_label, &self.form.fill, FILLS) {
            self.form.fill = value
        }
        self.commands(ui, panel, target)
    }

    fn commands(
        &mut self,
        ui: &mut Ui,
        panel: &Inspector<'_>,
        target: Option<(usize, usize)>,
    ) -> Option<Draft> {
        let s = panel.source;
        let book = &self.book;
        let old = target.map(|(i, cell)| Form::read(s, book, i, cell));
        let changed = old.as_ref() != Some(&self.form);
        let plan = match target {
            None => book.insert_at(self.form.place),
            Some((i, _)) => book.place(i, self.form.place),
        };
        let validation = self.form.validate(book, target);
        let mut draft = None;
        let p = panel.palette;
        ui.horizontal_wrapped(|ui| {
            let title = if target.is_some() { "Apply" } else { "Add" };
            if action(ui, p, title, changed && validation.is_ok() && plan.is_ok()) {
                let props = Some((&self.form, target.map_or(0, |x| x.1)));
                draft = Some(plan.and_then(|plan| book.commit(s, plan, props)));
            }
            if let Some(old) = old
                && changed
                && tool(ui, p, "Reset").clicked()
            {
                self.form = old;
                self.note = None;
            }
            if let Some((i, offset)) = target
                && let Some(edit) = book.item_actions(ui, panel, i, offset, &mut self.splitting)
            {
                draft = Some(edit)
            }
        });
        if let Err(hint) = plan.and(validation)
            && !self.form.name.is_empty()
        {
            ui.colored_label(ui.visuals().warn_fg_color, hint);
        } else if target.is_none() && !book.stream() {
            ui.weak("Choose a free position here or on the drawing.");
        }
        draft
    }
}

impl Book {
    fn item_actions(
        &self,
        ui: &mut Ui,
        panel: &Inspector<'_>,
        i: usize,
        offset: usize,
        splitting: &mut Option<Partition>,
    ) -> Option<Draft> {
        let s = panel.source;
        let p = panel.palette;
        let mut draft = None;
        if self.items[i].series() {
            if tool(ui, p, "Append byte").clicked() {
                draft = Some(self.adjust_run(s, i, offset, true))
            }
            if tool(ui, p, "Remove byte").clicked() {
                draft = Some(self.adjust_run(s, i, offset, false))
            }
        } else if !self.items[i].gap() && tool(ui, p, "Duplicate").clicked() {
            draft = Some(self.duplicate(s, i));
        }
        if self.items[i].splittable(self) && tool(ui, p, "Split").clicked() {
            *splitting = Some(Partition {
                item: i,
                left: self.items[i].place.size / 2,
                name: String::new(),
            })
        }
        let remove = if self.items[i].series() {
            "Remove run"
        } else {
            "Remove"
        };
        if tool(ui, p, remove).clicked() {
            draft = Some(self.remove(s, i))
        }
        draft
    }
}

impl Slots {
    pub(super) fn split_controls(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
    ) -> Option<Draft> {
        let split = self.splitting.as_mut()?;
        let item = &self.book.items[split.item];
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Split {}", short(&item.label, 24)));
            panel.line(ui, item.span.clone());
        });
        let (left, right) = split.halves(item.place);
        ui.label(format!(
            "Keep {}  ·  New field {}",
            self.book.span_label(left.size),
            self.book.span_label(right.size)
        ));
        ui.add(egui::Slider::new(&mut split.left, 1..=item.place.size - 1).text("First width"));
        field(ui, &mut split.name, "Second field name", 218.);
        let mut next = None;
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            if action(
                ui,
                panel.palette,
                "Split field",
                !split.name.trim().is_empty(),
            ) {
                next = Some(split.apply(&self.book, panel.source))
            }
            cancel = tool(ui, panel.palette, "Cancel").clicked();
        });
        if cancel {
            self.splitting = None
        }
        next
    }
}
