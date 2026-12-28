use super::*;

impl Form {
    fn controls(&mut self, ui: &mut Ui, s: &str, page: &Page, decl: Option<&Declaration>) {
        ui.label("Direction");
        let compact = ui.available_width() < 258.;
        ui.horizontal_wrapped(|ui| {
            for d in Direction::ALL {
                let allowed = decl.is_none_or(|g| g.accepts(s, d));
                ui.add_enabled_ui(allowed, |ui| {
                    let label = if compact && d == Direction::Io {
                        "I/O"
                    } else {
                        d.label()
                    };
                    ui.selectable_value(&mut self.dir, d, label)
                        .on_hover_text(d.label())
                })
                .response
                .on_disabled_hover_text(
                    "An output register cannot become an input wire without a type change.",
                );
            }
        });
        ui.add_space(5.);
        self.width_controls(ui, s, page, decl);
    }
    fn width_controls(&mut self, ui: &mut Ui, s: &str, page: &Page, decl: Option<&Declaration>) {
        ui.label("Bus width");
        if decl.is_some_and(|d| !d.editable_width(s, page.vhdl)) {
            ui.weak("Edit the custom type, default or bounds in Source.");
            return;
        }
        let compact = ui.available_width() < 260.;
        ui.horizontal_wrapped(|ui| {
            if compact {
                ui.spacing_mut().item_spacing.x = 2.;
            }
            for n in [1, 4, 8, 16, 32, 64] {
                ui.selectable_value(
                    &mut self.width,
                    Width::Bits(n),
                    if n == 1 && !compact {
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
                } else if page.vhdl {
                    "Use generic".into()
                } else {
                    "Use parameter".into()
                };
                egui::ComboBox::from_id_salt("width_param")
                    .selected_text(short(&mode, 18))
                    .show_ui(ui, |ui| {
                        for param in &page.params {
                            let n = param
                                .number(s)
                                .map_or_else(String::new, |n| format!("   {n}"));
                            ui.add_enabled_ui(param.allows_width(s), |ui| {
                                ui.selectable_value(
                                    &mut self.width,
                                    Width::Parameter(param.name.clone()),
                                    format!("{}{n}", param.name),
                                )
                            })
                            .response
                            .on_disabled_hover_text("A width needs a positive number.");
                        }
                    });
            }
        });
    }

    pub(super) fn new_port(
        &mut self,
        ui: &mut Ui,
        panel: &Inspector<'_>,
        page: &Page,
        focus: &mut bool,
    ) -> Draft {
        ui.strong("New port");
        let enter = text_field(ui, &mut self.name, "Port name", focus, 188., 96);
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
        if action(ui, panel.palette, "Add port", valid) || valid && enter {
            return Some((
                page.add(panel.source, self, self.after)?,
                self.name.trim().into(),
            ));
        }
        None
    }

    fn name_control(
        &mut self,
        ui: &mut Ui,
        page: &Page,
        i: usize,
        focus: &mut bool,
    ) -> (bool, bool) {
        let pin = &page.ports[i];
        let enter = ui
            .add_enabled_ui(!pin.referenced, |ui| {
                text_field(ui, &mut self.name, "Port name", focus, 201., 96)
            })
            .inner;
        let valid = self.name.trim() == pin.name || page.valid_name(self.name.trim(), Some(i));
        if pin.referenced {
            ui.weak("Name also used elsewhere. Rename references in Source.");
        } else if !valid {
            ui.weak("Choose an unused HDL identifier.");
        }
        (valid, enter)
    }
    fn edit_pin(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        page: &Page,
        i: usize,
        focus: &mut bool,
    ) -> Draft {
        let s = panel.source;
        let pin = &page.ports[i];
        let d = &page.groups[pin.group];
        ui.horizontal_wrapped(|ui| {
            ui.strong("Port");
            panel.line(ui, d.span.clone());
            ui.weak(short(&s[d.ty.clone()], 30));
        });
        let (valid, enter) = self.name_control(ui, page, i, focus);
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
            if action(ui, panel.palette, "Apply pin", valid && changed) || valid && changed && enter
            {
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
        if changed {
            return next;
        }
        ui.separator();
        if let Some(draft) = arrange(ui, panel, page, i) {
            return Some(draft);
        }
        self.split_control(ui, panel, page, i)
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
                let enter = text_field(ui, &mut self.section, "Section here", &mut false, 147., 96);
                if action(ui, panel.palette, "Start section", plain(&self.section))
                    || enter && plain(&self.section)
                {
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
    let compact = ui.available_width() < 292.;
    let button = |icon, name: &'static str| {
        if compact {
            ButtonRole::Secondary
                .button_with_icon(Some(icon), "", panel.palette)
                .compact()
        } else {
            ButtonRole::Secondary.button(name, panel.palette).compact()
        }
    };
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
        let copy = button(Icon::Copy, "Duplicate");
        if ui
            .add_enabled(
                !d.comments && page.ports.len() + page.params.len() < 512,
                copy,
            )
            .on_hover_text("Duplicate this port")
            .clicked()
        {
            result = page.duplicate(s, i);
        }
        let removable = page.can_remove(i);
        let button = button(Icon::Trash, "Remove port");
        if ui
            .add_enabled(removable, button)
            .on_hover_text("Remove this port")
            .on_disabled_hover_text("Keep referenced pins and each section's last pin.")
            .clicked()
        {
            result = page.remove(s, i).map(|s| (s, String::new()));
        }
    });
    result
}
impl Ports {
    pub(super) fn pin(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Draft {
        let page = &self.pages[self.current];
        let s = panel.source;
        let draft = self.form.edit_pin(ui, panel, page, i, &mut self.focus);
        if draft.is_some() || self.form != self.original {
            return draft;
        }
        let pin = &page.ports[i];
        let d = &page.groups[pin.group];
        let bits = d.resolved(s, page, None);
        let mut go = None;
        for (k, p) in page
            .params
            .iter()
            .enumerate()
            .filter(|(_, p)| p.drives(pin.group))
        {
            let count = bits.map_or_else(String::new, |n| format!("   ·   {n} bits"));
            let label = format!("{}  {}{count}", page.parameter_label(), short(&p.name, 18));
            if ui
                .selectable_label(false, label)
                .on_hover_text("Show the default and all linked ports")
                .clicked()
            {
                go = Some(k);
            }
        }
        let mut edit = None;
        let mut link = false;
        ui.horizontal_wrapped(|ui| {
            if d.reversed(s, page.vhdl).is_some() {
                let flip = ButtonRole::Secondary
                    .button("Flip range", panel.palette)
                    .compact();
                if ui
                    .add(flip)
                    .on_hover_text("Exchange the two ends of the bus range")
                    .clicked()
                {
                    edit = page.flip(s, i).map(|s| (s, pin.name.clone()));
                }
            }
            if let Width::Parameter(_) = self.form.width
                && let Some(n) = bits.filter(|n| (1..=4096).contains(n))
            {
                let fixed = ButtonRole::Secondary
                    .button(format!("Use {n} bits"), panel.palette)
                    .compact();
                if ui
                    .add(fixed)
                    .on_hover_text("Replace this link with a fixed width")
                    .clicked()
                {
                    self.form.width = Width::Bits(n as u16);
                }
            } else if d.editable_width(s, page.vhdl) {
                let button = ButtonRole::Secondary
                    .button_with_icon(Some(Icon::Plus), page.parameter_label(), panel.palette)
                    .compact();
                link = ui
                    .add(button)
                    .on_hover_text("Create a new width for this pin")
                    .clicked();
            }
        });
        if let Some(k) = go {
            self.jump(s, Target::Parameter(k));
        }
        if link {
            self.create(s, Target::NewParameter);
        }
        edit
    }
}

impl Form {
    fn choose_bundle(&mut self, ui: &mut Ui) {
        ui.strong("New bundle");
        let was = self.bundle;
        egui::ComboBox::from_id_salt("signal_group")
            .selected_text(was.title())
            .width(218.)
            .show_ui(ui, |ui| {
                for preset in Bundle::ALL {
                    ui.selectable_value(&mut self.bundle, preset, preset.title());
                }
            });
        if was != self.bundle {
            if self.section == was.title() {
                self.section = self.bundle.title().into();
            }
            if self.name == was.prefix() {
                self.name = self.bundle.prefix().into();
            }
        }
    }

    pub(super) fn bundle_panel(
        &mut self,
        ui: &mut Ui,
        panel: &Inspector<'_>,
        page: &Page,
        focus: &mut bool,
    ) -> Draft {
        self.choose_bundle(ui);
        let mut enter = false;
        for (field, label) in [(&mut self.name, "Prefix"), (&mut self.section, "Heading")] {
            ui.horizontal_wrapped(|ui| {
                ui.add_sized([64., 23.], egui::Label::new(label));
                enter |= text_field(ui, field, label, focus, 182., 80);
            });
        }
        ui.horizontal_wrapped(|ui| {
            let [a, b] = self.bundle.roles();
            ui.selectable_value(&mut self.dir, Direction::Input, a);
            ui.selectable_value(&mut self.dir, Direction::Output, b);
        });
        let s = panel.source;
        if self.bundle == Bundle::Stream {
            self.width_controls(ui, s, page, None);
        }
        ui.separator();
        let mut names_ok = true;
        for (name, dir, width) in self.signals() {
            let valid = page.valid_name(&name, None);
            names_ok &= valid;
            ui.horizontal_wrapped(|ui| {
                ui.add_sized([58., 22.], egui::Label::new(dir.label()));
                if valid {
                    ui.monospace(short(&name, 22));
                } else {
                    ui.colored_label(ui.visuals().warn_fg_color, short(&name, 22));
                }
                if width != Width::Bits(1) {
                    ui.weak(width.label());
                }
            });
        }
        if !names_ok {
            ui.weak("Use a prefix that gives each pin a unique HDL name.");
        }
        let valid = names_ok
            && plain(&self.section)
            && page.ports.len() + page.params.len() + self.signals().count() <= 512;
        if action(ui, panel.palette, "Add bundle", valid) || enter && valid {
            let key = format!("#{}", page.sections.len());
            return Some((page.add_bundle(s, self)?, key));
        }
        None
    }
}
