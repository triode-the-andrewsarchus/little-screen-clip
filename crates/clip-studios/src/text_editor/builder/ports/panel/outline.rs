use super::*;

impl Page {
    fn parameter_list(
        &self,
        ui: &mut Ui,
        s: &str,
        matches: impl Fn(&str) -> bool,
    ) -> (Option<Target>, Option<Target>) {
        let mut first = None;
        let mut pick = None;
        for (i, p) in self
            .params
            .iter()
            .enumerate()
            .filter(|(_, p)| matches(&p.name))
        {
            let value = p.value.as_ref().map_or("", |r| &s[r.clone()]);
            let uses = self.dependents(i).count();
            let key = Target::Parameter(i);
            first.get_or_insert(key);
            let name = short(&p.name, 18);
            let label = format!(
                "{name}   {}   ·   {}",
                short(value, 10),
                units(uses, "port")
            );
            if ui
                .selectable_label(false, label)
                .on_hover_text(&s[p.line.clone()])
                .clicked()
            {
                pick = Some(key);
            }
        }
        (first, pick)
    }

    pub(super) fn pin_link(
        &self,
        ui: &mut Ui,
        s: &str,
        i: usize,
        preview: Option<(usize, u32)>,
    ) -> bool {
        let pin = &self.ports[i];
        let d = &self.groups[pin.group];
        let dir = match d.dir {
            Direction::Input => "IN",
            Direction::Output => "OUT",
            Direction::Io => "I/O",
        };
        let width = match d.resolved(s, self, preview) {
            Some(1) if d.width(s, self.vhdl) == Width::Bits(1) => String::new(),
            Some(1) => "1 bit".into(),
            Some(n) => format!("{n} bits"),
            None => short(&d.width(s, self.vhdl).label(), 12),
        };
        ui.horizontal(|ui| {
            ui.add_sized(
                [32., 20.],
                egui::Label::new(egui::RichText::new(dir).small().weak()),
            );
            let click = ui
                .selectable_label(false, short(&pin.name, 20))
                .on_hover_text(&s[d.span.clone()])
                .clicked();
            ui.weak(width);
            click
        })
        .inner
    }
}

impl Ports {
    pub(super) fn outline(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) {
        let page = &self.pages[self.current];
        let s = panel.source;
        ui.horizontal_wrapped(|ui| {
            ui.strong(units(page.ports.len(), "port"));
            ui.weak(units(
                page.params.len(),
                if page.vhdl { "generic" } else { "parameter" },
            ));
            panel.line(ui, page.title.clone());
        });
        let enter = text_field(
            ui,
            &mut self.query,
            "Find a pin, section or width",
            &mut self.focus,
            ui.available_width() - 8.,
            96,
        );
        let query = self.query.trim().to_ascii_lowercase();
        let matches = |label: &str| query.is_empty() || label.to_ascii_lowercase().contains(&query);
        ui.spacing_mut().interact_size.y = 22.;
        ui.spacing_mut().item_spacing.y = 2.;
        let (mut first, mut pick) = page.parameter_list(ui, s, matches);
        let mut previous = None;
        for (i, pin) in page.ports.iter().enumerate() {
            let d = &page.groups[pin.group];
            let section = &page.sections[d.section];
            let name = section.label(s);
            if ![&pin.name, name, &s[d.ty.clone()]].into_iter().any(matches) {
                continue;
            }
            if previous != Some(d.section) {
                previous = Some(d.section);
                ui.separator();
                let label = egui::RichText::new(short(name, 32)).strong();
                if section.heading.is_none() {
                    ui.label(label);
                } else {
                    let key = Target::Section(d.section);
                    if !query.is_empty() && matches(name) {
                        first.get_or_insert(key);
                    }
                    if ui.selectable_label(false, label).clicked() {
                        pick = Some(key);
                    }
                }
            }
            let key = Target::Pin(i);
            first.get_or_insert(key);
            if page.pin_link(ui, s, i, None) {
                pick = Some(key);
            }
        }
        if first.is_none() {
            ui.weak("No matching declarations.");
        }
        if let Some(target) = pick.or_else(|| enter.then_some(first).flatten()) {
            self.jump(s, target);
        }
        ui.separator();
        ui.weak("Widths use decimal defaults. Verify the implementation in your HDL tools.");
    }
}
