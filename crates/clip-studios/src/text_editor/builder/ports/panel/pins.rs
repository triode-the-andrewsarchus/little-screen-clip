use super::*;

impl Form {
    fn controls(&mut self, ui: &mut Ui, s: &str, page: &Page, decl: Option<&Declaration>) {
        ui.label("Direction");
        ui.horizontal_wrapped(|ui| {
            for d in Direction::ALL {
                let allowed = decl.is_none_or(|g| g.accepts(s, d));
                ui.add_enabled_ui(allowed, |ui| {
                    ui.selectable_value(&mut self.dir, d, d.label())
                })
                .response
                .on_disabled_hover_text(
                    "An output register cannot become an input wire without a type change.",
                );
            }
        });
        ui.add_space(5.);
        ui.label("Bus width");
        if self.width == Width::Computed {
            ui.weak("Edit the custom type or bounds in Source.");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for n in [1, 4, 8, 16, 32, 64] {
                ui.selectable_value(
                    &mut self.width,
                    Width::Bits(n),
                    if n == 1 {
                        "Scalar".into()
                    } else {
                        n.to_string()
                    },
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            if let Width::Bits(bits) = &mut self.width {
                let suffix = if *bits == 1 { " bit" } else { " bits" };
                ui.add(
                    egui::DragValue::new(bits)
                        .range(1..=4096)
                        .clamp_existing_to_range(false)
                        .suffix(suffix),
                );
            }
            if !page.params.is_empty() {
                let mode = if matches!(self.width, Width::Parameter(_)) {
                    self.width.label()
                } else {
                    "Use parameter".into()
                };
                egui::ComboBox::from_id_salt("width_param")
                    .selected_text(mode)
                    .show_ui(ui, |ui| {
                        for param in &page.params {
                            ui.selectable_value(
                                &mut self.width,
                                Width::Parameter(param.name.clone()),
                                &param.name,
                            );
                        }
                    });
            }
        });
    }

    pub(super) fn new_port(&mut self, ui: &mut Ui, panel: &Inspector<'_>, page: &Page) -> Draft {
        ui.strong("New port");
        field(ui, &mut self.name, "Port name", 188.);
        let valid = page.valid_name(self.name.trim(), None);
        if !valid && !self.name.is_empty() {
            ui.weak("Choose an unused HDL identifier.");
        }
        self.controls(ui, panel.source, page, None);
        if !page.groups.is_empty() {
            ui.separator();
            let place = |i: usize| {
                format!(
                    "After  {}",
                    short(
                        &panel.source[page.groups[i].names.last().unwrap().clone()],
                        18
                    )
                )
            };
            egui::ComboBox::from_id_salt("insert_pin")
                .selected_text(self.after.map_or_else(|| "End of list".into(), place))
                .width(188.)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.after, None, "End of list");
                    for i in 0..page.groups.len() {
                        ui.selectable_value(&mut self.after, Some(i), place(i));
                    }
                });
        }
        if action(ui, panel.palette, "Add port", valid) {
            return Some((
                page.add(panel.source, self, self.after)?,
                self.name.trim().into(),
            ));
        }
        None
    }

    pub(super) fn pin(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        page: &Page,
        i: usize,
    ) -> Draft {
        let s = panel.source;
        let pin = &page.ports[i];
        let d = &page.groups[pin.group];
        ui.horizontal_wrapped(|ui| {
            ui.strong("Port");
            panel.line(ui, d.span.clone());
            ui.weak(short(&s[d.ty.clone()], 30));
        });
        ui.add_enabled_ui(!pin.referenced, |ui| {
            field(ui, &mut self.name, "Port name", 201.)
        });
        let valid = self.name.trim() == pin.name || page.valid_name(self.name.trim(), Some(i));
        if pin.referenced {
            ui.weak("Name also used elsewhere. Rename references in Source.");
        } else if !valid {
            ui.weak("Choose an unused HDL identifier.");
        }
        ui.add_enabled_ui(!d.comments || d.names.len() == 1, |ui| {
            self.controls(ui, s, page, Some(d))
        });
        if d.names.len() > 1 {
            ui.weak(if d.comments {
                "Edit the commented declaration in Source."
            } else {
                "Direction and width changes split this pin from the shared declaration."
            });
        }
        let changed = self.name.trim() != pin.name
            || self.dir != d.dir
            || self.width != d.width(s, page.vhdl);
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            if action(ui, panel.palette, "Apply pin", valid && changed) {
                next = page.edit(s, i, self).map(|s| (s, self.name.trim().into()));
            }
            if ui
                .add_enabled(
                    changed,
                    ButtonRole::Secondary
                        .button("Reset", panel.palette)
                        .compact(),
                )
                .clicked()
            {
                *self = Self::read(s, page, Target::Pin(i));
            }
        });
        ui.separator();
        if let Some(draft) = arrange(ui, panel, page, i) {
            return Some(draft);
        }
        next.or_else(|| self.split_control(ui, panel, page, i))
    }

    fn split_control(
        &mut self,
        ui: &mut Ui,
        panel: &Inspector<'_>,
        page: &Page,
        i: usize,
    ) -> Draft {
        let pin = &page.ports[i];
        let d = &page.groups[pin.group];
        let s = panel.source;
        let mut next = None;
        let can_split = (page.sections[d.section].heading.is_none()
            || page.sections[d.section].first != pin.group)
            && pin.span == d.names[0];
        if can_split {
            ui.horizontal_wrapped(|ui| {
                field(ui, &mut self.section, "Section here", 147.);
                if action(ui, panel.palette, "Start section", plain(&self.section)) {
                    next = page
                        .divide(s, i, &self.section)
                        .map(|s| (s, pin.name.clone()));
                }
            });
        }
        next
    }
}

fn arrange(ui: &mut Ui, panel: &Inspector<'_>, page: &Page, i: usize) -> Draft {
    let s = panel.source;
    let pin = &page.ports[i];
    let d = &page.groups[pin.group];
    let mut result = None;
    let same_side = |j: &usize| page.groups[page.ports[*j].group].dir.right() == d.dir.right();
    let above = (0..i).rev().find(same_side);
    let below = (i + 1..page.ports.len()).find(same_side);
    let arrows = [
        (above, Icon::ArrowUp, "Move up"),
        (below, Icon::ArrowDown, "Move down"),
    ];
    ui.horizontal_wrapped(|ui| {
        for (other, icon, hint) in arrows {
            let button = ButtonRole::Secondary
                .button_with_icon(Some(icon), "", panel.palette)
                .compact();
            let movable =
                !d.comments && other.is_some_and(|j| !page.groups[page.ports[j].group].comments);
            if ui
                .add_enabled(movable, button)
                .on_hover_text(hint)
                .clicked()
                && let Some(j) = other
            {
                result = page.exchange(s, i, j).map(|s| (s, pin.name.clone()));
            }
        }
        let removable = page.can_remove(i);
        let button = ButtonRole::Secondary
            .button("Remove port", panel.palette)
            .compact();
        if ui
            .add_enabled(removable, button)
            .on_disabled_hover_text("Keep referenced pins and each section's last pin.")
            .clicked()
        {
            result = page.remove(s, i).map(|s| (s, String::new()));
        }
    });
    result
}
