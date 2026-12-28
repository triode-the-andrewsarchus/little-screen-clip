use super::*;

impl Ports {
    pub(super) fn new_parameter(&mut self, ui: &mut Ui, panel: &Inspector<'_>) -> Draft {
        let page = &self.pages[self.current];
        let s = panel.source;
        let kind = page.parameter_label().to_ascii_lowercase();
        let form = &mut self.form;
        ui.strong(format!("New {kind}"));
        ui.label("Name");
        let mut enter = text_field(ui, &mut form.name, "Width name", &mut self.focus, 210., 96);
        let valid = page.valid_name(form.name.trim(), None);
        if !valid {
            ui.weak("Choose an unused HDL identifier.");
        }
        ui.label("Default");
        enter |= text_field(ui, &mut form.value, "Decimal number", &mut false, 115., 10);
        let value = form.value.trim();
        let positive =
            value.parse::<u32>().is_ok_and(|n| n > 0) && value.bytes().all(|c| c.is_ascii_digit());
        if !positive {
            ui.weak("Enter a positive decimal number.");
        }
        ui.separator();
        ui.label("Drive a port");
        let label = |i: usize| short(&page.ports[i].name, 24);
        egui::ComboBox::from_id_salt("new_link")
            .selected_text(form.link.map_or_else(|| "No link yet".into(), label))
            .width(180.)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut form.link, None, "No link yet");
                for (i, pin) in page.ports.iter().enumerate() {
                    if page.groups[pin.group].editable_width(s, page.vhdl) {
                        ui.selectable_value(&mut form.link, Some(i), label(i));
                    }
                }
            });
        ui.weak("You can also drag a width onto a pin in the drawing.");
        let ready = valid && positive && page.ports.len() + page.params.len() < 512;
        if action(ui, panel.palette, &format!("Add {kind}"), ready) || enter && ready {
            return Some((page.add_parameter(s, form)?, form.name.trim().into()));
        }
        None
    }

    pub(super) fn parameter(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Draft {
        let page = &self.pages[self.current];
        let s = panel.source;
        let param = &page.params[i];
        ui.horizontal_wrapped(|ui| {
            ui.strong(page.parameter_label());
            panel.line(ui, param.line.clone());
        });
        let enter = self.form.parameter_fields(ui, s, param, &mut self.focus);
        let changes = page.parameter_changes(s, i, &self.form);
        if let Err(msg) = changes.as_ref() {
            ui.colored_label(ui.visuals().warn_fg_color, *msg);
        }
        let ready = changes.as_ref().is_ok_and(|c| !c.is_empty());
        let label = if self.form.name.trim() == param.name {
            "Apply default"
        } else {
            "Apply changes"
        };
        let apply = ui
            .horizontal_wrapped(|ui| {
                let apply = action(ui, panel.palette, label, ready);
                let button = ButtonRole::Secondary
                    .button("Reset", panel.palette)
                    .compact();
                if ui.add_enabled(self.form != self.original, button).clicked() {
                    self.form = self.original.clone();
                }
                apply
            })
            .inner;
        if (apply || enter) && ready {
            return Some((patches(s, changes.ok()?), self.form.name.trim().into()));
        }
        ui.separator();
        self.parameter_uses(ui, panel, i)
    }

    fn parameter_uses(&mut self, ui: &mut Ui, panel: &Inspector<'_>, i: usize) -> Draft {
        let page = self.page();
        let s = panel.source;
        let used = page.dependents(i).collect::<Vec<_>>();
        let mut go = None;
        if used.is_empty() {
            ui.weak("No ports use this width yet.");
            let delete = page.parameter_extent(s, i);
            let button = ButtonRole::Secondary
                .button("Remove unused", panel.palette)
                .compact();
            if ui
                .add_enabled(delete.is_some(), button)
                .on_disabled_hover_text(
                    "Check comments, shared declarations and other uses in Source.",
                )
                .clicked()
            {
                return Some((page.remove_parameter(s, i)?, String::new()));
            }
        } else {
            ui.strong(format!("Drives {}", units(used.len(), "port")));
            let preview = self.preview(s);
            if let Some((_, n)) = preview {
                ui.weak(format!("Preview with a default of {n}"));
            } else {
                ui.weak("Widths at the current default");
            }
            for j in used {
                if page.pin_link(ui, s, j, preview) {
                    go = Some(Target::Pin(j));
                }
            }
        }
        if page.params[i].allows_width(s) {
            ui.weak("Drag this width to another pin to link it.");
        }
        if let Some(target) = go {
            self.jump(s, target);
        }
        None
    }
}

impl Form {
    fn parameter_fields(
        &mut self,
        ui: &mut Ui,
        s: &str,
        param: &source::Parameter,
        focus: &mut bool,
    ) -> bool {
        ui.label("Name");
        let mut enter = false;
        if param.external {
            ui.strong(&param.name);
            ui.weak("Name also used outside bus ranges. Rename it in Source.");
        } else {
            enter = text_field(ui, &mut self.name, "Name", focus, 210., 96);
        }
        ui.label("Default value");
        if param.shared || param.number(s).is_none() {
            if !self.value.is_empty() {
                ui.monospace(short(&self.value, 42));
            }
            ui.weak("Edit this shared or symbolic default in Source.");
        } else {
            enter |= text_field(ui, &mut self.value, "Decimal number", focus, 136., 10);
        }
        enter
    }
}
