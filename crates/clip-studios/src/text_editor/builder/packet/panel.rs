use super::*;
use plot::Drag;
use settings::OptionEdit;

impl Packet {
    pub(super) fn toolbar(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View) -> Option<Edit> {
        ui.add_space(5.);
        let compact = ui.available_width() < 610.;
        let mut op = None;
        ui.horizontal_wrapped(|ui| {
            op = self
                .title
                .show(ui, &self.doc.source, p, if compact { 16 } else { 22 })
                .map(Edit::Title);
            ui.separator();
            let width = self.doc.width;
            ui.label(units(width, "bit"));
            if width.is_multiple_of(8) && !compact {
                ui.weak(units(width / 8, "byte"));
            }
            ui.separator();
            if ui
                .add_enabled(
                    self.can_add(),
                    Secondary
                        .button_with_icon(Some(Icon::Plus), "Field", p)
                        .compact(),
                )
                .on_hover_text("Append a field to the packet")
                .clicked()
            {
                view.matrix = false;
                self.begin(Mode::Append);
            }
            if toggle(ui, &mut view.matrix, "List")
                .on_hover_text("Find fields by name or bit number")
                .changed()
            {
                self.reveal = true;
            }
            if !view.matrix {
                bit_grid::zoom(ui, p, view);
            }
        });
        if view.matrix {
            self.filter(ui, p);
        } else if let Some(value) = self.layout_controls(ui) {
            op = Some(Edit::Option(value));
        }
        op
    }

    fn layout_controls(&mut self, ui: &mut Ui) -> Option<OptionEdit> {
        let layout = &self.doc.layout;
        let mut setting = None;
        let compact = ui.available_width() < 580.;
        ui.horizontal_wrapped(|ui| {
            ui.label("Bits per row");
            ui.add_enabled_ui(layout.editable(OptionEdit::Columns(layout.columns)), |ui| {
                let width = ui
                    .add(egui::DragValue::new(&mut self.columns).range(1..=settings::MAX_COLUMNS))
                    .on_hover_text("Drag or enter an exact row width");
                let mut commit = width.drag_stopped() || width.lost_focus();
                for n in [8, 16, 32, 64] {
                    if n != 64 || !compact {
                        commit |= choice(ui, &mut self.columns, n, n.to_string()).changed();
                    }
                }
                if commit && self.columns != layout.columns {
                    setting = Some(OptionEdit::Columns(self.columns));
                }
            })
            .response
            .on_disabled_hover_text("Edit this width in Source");
            ui.separator();
            for (key, mut value, label, hint) in [
                (
                    OptionEdit::Reverse,
                    layout.reverse,
                    "Descending",
                    "Put the lowest bit at the right of each row",
                ),
                (
                    OptionEdit::Numbers,
                    layout.numbers,
                    "Bit numbers",
                    "Show bit positions on the map and in Rendered",
                ),
            ] {
                if ui
                    .add_enabled(layout.editable(key), egui::Checkbox::new(&mut value, label))
                    .on_hover_text(hint)
                    .on_disabled_hover_text("Edit this setting in Source")
                    .changed()
                {
                    setting = Some(key);
                }
            }
        });
        setting
    }

    fn filter(&mut self, ui: &mut Ui, p: &AppPalette) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Find");
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.query)
                        .desired_width(175.)
                        .hint_text("Field name or bit")
                        .char_limit(100),
                )
                .changed()
            {
                self.reveal = true;
            }
            ui.weak(units(self.matches().len(), "field"));
            if !self.query.is_empty() && ui.add(Secondary.button("Clear", p).compact()).clicked() {
                self.query.clear();
                self.reveal = true;
            }
        });
    }

    pub(super) fn inspector(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<Edit> {
        let p = panel.palette;
        if let Some(Drag::Resize(at)) = self.drag {
            self.redistributing(ui, p, at);
            return None;
        }
        self.summary(ui, panel);
        if let Some(op) = self.field_editor(ui, p) {
            return Some(op);
        }
        if self.pending() {
            if ui.add(Secondary.button("Cancel", p).compact()).clicked() {
                self.cancel();
            }
            return None;
        }
        if self.mode != Mode::Edit {
            return None;
        }
        ui.separator();
        self.actions(ui, panel)
    }

    fn summary(&self, ui: &mut Ui, panel: &mut Inspector<'_>) {
        let field = self.doc.fields.get(self.index);
        let first = match self.mode {
            Mode::Edit => field.unwrap().bits.start,
            Mode::Append => self.doc.width,
            Mode::After => field.unwrap().bits.end,
            Mode::Split => field.unwrap().bits.end - self.form.width,
        };
        let caption = match self.mode {
            Mode::Edit => format!("Field {}", self.index + 1),
            Mode::Append => "New field".into(),
            Mode::After => "Insert field".into(),
            Mode::Split => "Split field".into(),
        };
        let first_byte = first / 8;
        let last_byte = (first + self.form.width - 1) / 8;
        let offset = first % 8;
        let location = format!(
            "{} {}    ·    Bit offset {offset}",
            if first_byte == last_byte {
                "Byte"
            } else {
                "Bytes"
            },
            address(&(first_byte..last_byte + 1))
        );
        let compact = ui.available_width() < 284.;
        ui.horizontal_wrapped(|ui| {
            let color = if self.mode == Mode::Edit {
                drawing::series(panel.palette, self.index)
            } else {
                WorkbenchColors::from_palette(panel.palette).success
            };
            ui.colored_label(color, "●");
            ui.strong(caption);
            ui.label(format!(
                "{} {}",
                if self.form.width == 1 { "Bit" } else { "Bits" },
                address(&(first..first + self.form.width))
            ))
            .on_hover_text(&location);
            if self.mode == Mode::Edit
                && let Some(f) = field
            {
                panel.line(ui, f.statement.clone());
            }
        });
        if !compact {
            ui.small(location);
        }
    }

    fn field_editor(&mut self, ui: &mut Ui, p: &AppPalette) -> Option<Edit> {
        let limit = self.limit();
        let compact = ui.available_width() < 284.;
        let width = (ui.available_width() - 72.).clamp(90., 230.);
        let enter = ui
            .horizontal_wrapped(|ui| {
                ui.label("Name");
                text_field(
                    ui,
                    &mut self.form.name,
                    "Field name",
                    &mut self.focus_name,
                    width,
                    4096,
                )
            })
            .inner;
        ui.horizontal_wrapped(|ui| {
            ui.label("Bits");
            ui.add(egui::DragValue::new(&mut self.form.width).range(1..=limit));
            for n in [1, 4, 8, 16, 32] {
                if n <= limit && !(compact && n == 32) {
                    choice(ui, &mut self.form.width, n, n.to_string());
                }
            }
        });
        let mut commit = false;
        ui.horizontal_wrapped(|ui| {
            choice(ui, &mut self.form.relative, false, "Range")
                .on_hover_text("Write the absolute first and last bit");
            choice(ui, &mut self.form.relative, true, "+Width")
                .on_hover_text("Write the bit count relative to the preceding field");
            ui.separator();
            let label = match self.mode {
                Mode::Edit => "Apply",
                Mode::Split => "Split",
                _ => "Add",
            };
            let valid = self.mode != Mode::Edit || self.pending();
            commit = action(ui, p, label, valid) || valid && enter;
        });
        commit.then(|| self.submit())
    }

    fn actions(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<Edit> {
        let p = panel.palette;
        let i = self.index;
        let last = self.doc.fields.len() - 1;
        let compact = ui.available_width() < 284.;
        let mut op = None;
        ui.horizontal_wrapped(|ui| {
            let split = self.doc.fields[i].bits.len() > 1 && self.doc.fields.len() < MAX_FIELDS;
            if ui
                .add_enabled(
                    split,
                    Secondary
                        .button_with_icon(Some(Icon::Scissors), "Split", p)
                        .compact(),
                )
                .on_hover_text("Split here and drag the divider to choose the new field's width")
                .clicked()
            {
                panel.view.matrix = false;
                self.begin(Mode::Split);
            }
            if ui
                .add_enabled(
                    self.can_add(),
                    Secondary
                        .button(if compact { "Insert" } else { "Insert after" }, p)
                        .compact(),
                )
                .on_hover_text("Shift later fields forward")
                .clicked()
            {
                panel.view.matrix = false;
                self.begin(Mode::After);
            }
            if self.join(ui, p, compact) {
                op = Some(Edit::Join);
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (icon, step, hint) in [
                (Icon::ArrowUp, -1, "Move earlier"),
                (Icon::ArrowDown, 1, "Move later"),
            ] {
                let target = i.checked_add_signed(step).filter(|v| *v <= last);
                if ui
                    .add_enabled(
                        target.is_some(),
                        Secondary.button_with_icon(Some(icon), "", p).compact(),
                    )
                    .on_hover_text(hint)
                    .clicked()
                {
                    op = target.map(Edit::Move);
                }
            }
            if ui
                .add_enabled(
                    last > 0,
                    Destructive
                        .button_with_icon(Some(Icon::Trash), "Remove", p)
                        .compact(),
                )
                .on_hover_text("Remove this field and close the gap")
                .clicked()
            {
                op = Some(Edit::Remove);
            }
        });
        op
    }

    fn join(&self, ui: &mut Ui, p: &AppPalette, compact: bool) -> bool {
        let next = self.doc.fields.get(self.index + 1);
        let button = ui.add_enabled(
            next.is_some(),
            Secondary
                .button(if compact { "Join" } else { "Join next" }, p)
                .compact(),
        );
        egui::Popup::menu(&button)
            .show(|ui| {
                let Some(after) = next else {
                    return false;
                };
                let field = &self.doc.fields[self.index];
                ui.strong(format!(
                    "Join {} and {}?",
                    short(field.name(), 24),
                    short(after.name(), 24)
                ));
                ui.label(format!(
                    "Keep {} with {}.",
                    short(field.name(), 24),
                    units(field.bits.len() + after.bits.len(), "bit")
                ));
                action(ui, p, "Join", true)
            })
            .is_some_and(|r| r.inner)
    }

    fn redistributing(&self, ui: &mut Ui, p: &AppPalette, at: usize) {
        let i = self.index;
        let left = &self.doc.fields[i];
        let right = &self.doc.fields[i + 1];
        ui.strong(format!("Boundary at bit {at}"));
        for (index, field, width) in [
            (i, left, at - left.bits.start),
            (i + 1, right, right.bits.end - at),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(drawing::series(p, index), "●");
                ui.label(short(field.name(), 20));
                ui.strong(format!("{} → {}", field.bits.len(), units(width, "bit")));
            });
        }
        ui.small("Release to apply or press Esc to cancel.");
    }

    pub(super) fn hint(&self, ui: &mut Ui, list: bool) {
        if let Some(error) = self.note {
            ui.colored_label(ui.visuals().error_fg_color, error);
            return;
        }
        let text=match self.drag {
            Some(Drag::Move(to)) if to!=self.index => {
                let side=if to<self.index {"before"}else{"after"};
                format!("Move {} {side} {}    ·    Esc to cancel",short(self.doc.fields[self.index].name(),22),short(self.doc.fields[to].name(),22))
            }
            _ if list=>"Double-click to edit    ·    Up and Down select fields    ·    Enter edits the name".into(),
            _ if self.mode==Mode::Split=>"Drag the new divider to split the field    ·    Enter a name and choose Split".into(),
            _ if self.mode!=Mode::Edit=>"Drag to set the new width    ·    Complete the field in the inspector".into(),
            _=>"Drag a divider to share bits    ·    Drag a field to reorder    ·    Double-click to rename".into(),
        };
        ui.small(text);
    }
}
