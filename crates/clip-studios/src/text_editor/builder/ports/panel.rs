use super::*;
use crate::text_editor::FILLS;
use clip_ui::icons::Icon;
use drawing::Inspector;
mod pins;

fn section_name<'a>(section: &Section, s: &'a str) -> &'a str {
    let name = &s[section.title.clone()];
    if !name.is_empty() {
        name
    } else if section.heading.is_some() {
        &s[section.class.clone()]
    } else {
        "Ports"
    }
}

impl Ports {
    pub(super) fn toolbar(&mut self, ui: &mut Ui, view: &mut View, p: &AppPalette, s: &str) {
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            let page = self.page();
            ui.weak(if page.vhdl { "VHDL" } else { "Verilog" });
            if self.pages.len() == 1 {
                ui.strong(short(&page.name, 24));
            } else {
                let mut choice = self.current;
                egui::ComboBox::from_id_salt("hdl_interface")
                    .selected_text(short(&page.name, 24))
                    .show_ui(ui, |ui| {
                        for (i, part) in self.pages.iter().enumerate() {
                            ui.selectable_value(
                                &mut choice,
                                i,
                                format!("{}   {}", i + 1, part.name),
                            );
                        }
                    });
                if choice != self.current {
                    self.choose(choice);
                    view.reset();
                }
            }
            ui.separator();
            if ui
                .add(
                    ButtonRole::Primary
                        .button_with_icon(Some(Icon::Plus), "Port", p)
                        .compact(),
                )
                .clicked()
            {
                let after = match self.selected {
                    Some(Target::Pin(i)) => Some(self.page().ports[i].group),
                    Some(Target::Section(k)) => {
                        self.page().groups.iter().rposition(|g| g.section == k)
                    }
                    _ => None,
                };
                self.select(s, Some(Target::New));
                self.form.after = after;
            }
            if ui
                .selectable_label(self.selected.is_none(), "Outline")
                .clicked()
            {
                self.select(s, None);
            }
            ui.separator();
            view.controls(ui, p);
        });
    }

    fn outline(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) {
        let s = panel.source;
        let page = &self.pages[self.current];
        ui.horizontal_wrapped(|ui| {
            ui.strong(units(page.ports.len(), "port"));
            ui.weak(units(page.params.len(), "parameter"));
            panel.line(ui, page.title.clone());
        });
        if page.ports.len() > 10 {
            field(ui, &mut self.query, "Find a pin", 185.);
        }
        let query = self.query.to_ascii_lowercase();
        let mut pick = None;
        if !page.params.is_empty() {
            ui.separator();
            ui.strong(if page.vhdl { "Generics" } else { "Parameters" });
            for (i, param) in page.params.iter().enumerate() {
                let value = param.value.as_ref().map_or("", |r| &s[r.clone()]);
                if ui
                    .selectable_label(false, format!("{}    {}", param.name, short(value, 14)))
                    .clicked()
                {
                    pick = Some(Target::Parameter(i));
                }
            }
        }
        let mut previous = None;
        for (i, pin) in page.ports.iter().enumerate() {
            if !pin.name.to_ascii_lowercase().contains(&query) {
                continue;
            }
            let d = &page.groups[pin.group];
            if previous != Some(d.section) {
                let section = &page.sections[d.section];
                ui.separator();
                let label = egui::RichText::new(section_name(section, s)).strong();
                if section.heading.is_none() {
                    ui.label(label);
                } else if ui.selectable_label(false, label).clicked() {
                    pick = Some(Target::Section(d.section));
                }
                previous = Some(d.section);
            }
            let width = d.width(s, page.vhdl);
            let suffix = match width {
                Width::Bits(1) => String::new(),
                Width::Bits(n) => format!("[{n}]"),
                Width::Parameter(ref n) => format!("[{n}]"),
                _ => "…".into(),
            };
            let dir = match d.dir {
                Direction::Input => "IN",
                Direction::Output => "OUT",
                Direction::Io => "I/O",
            };
            ui.horizontal(|ui| {
                ui.add_sized(
                    [40., 24.],
                    egui::Label::new(egui::RichText::new(dir).small().weak()),
                );
                if ui
                    .selectable_label(false, short(&pin.name, 22))
                    .on_hover_text(&s[d.span.clone()])
                    .clicked()
                {
                    pick = Some(Target::Pin(i));
                }
                ui.weak(suffix);
            });
        }
        if let Some(target) = pick {
            self.select(s, Some(target));
        }
    }

    pub fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let Some(target) = self.selected else {
            self.outline(ui, panel);
            ui.separator();
            ui.weak("Symbolator reads declarations. Check the HDL implementation separately.");
            return None;
        };
        let page = &self.pages[self.current];
        let draft = match target {
            Target::Pin(i) => self.form.pin(ui, panel, page, i),
            Target::New => self.form.new_port(ui, panel, page),
            Target::Parameter(i) => self.form.parameter(ui, panel, &page.params[i]),
            Target::Section(i) => self.form.section(ui, panel, page, i),
        };
        let (text, key) = draft?;
        self.request(panel.view, &key);
        panel.view.reset();
        Some(text)
    }
}

type Draft = Option<(String, String)>;

impl Form {
    fn parameter(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        param: &source::Parameter,
    ) -> Draft {
        let s = panel.source;
        ui.horizontal_wrapped(|ui| {
            ui.strong(&param.name);
            panel.line(ui, param.line.clone());
        });
        ui.label("Default value");
        let Some(r) = param
            .value
            .as_ref()
            .filter(|r| s[(*r).clone()].parse::<u32>().is_ok())
        else {
            ui.weak("Edit this expression in Source.");
            return None;
        };
        field(ui, &mut self.name, "Decimal number", 136.);
        let value = self.name.trim();
        let valid = value.parse::<u32>().is_ok()
            && value != &s[r.clone()]
            && value.bytes().all(|c| c.is_ascii_digit());
        let apply = action(ui, panel.palette, "Apply default", valid);
        ui.separator();
        ui.weak("Symbolator keeps bus expressions symbolic. Check any width constraints in your HDL tools.");
        apply.then(|| (replace(s, r.clone(), value), param.name.clone()))
    }

    fn section(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, page: &Page, i: usize) -> Draft {
        let s = panel.source;
        let section = &page.sections[i];
        ui.horizontal_wrapped(|ui| {
            ui.strong("Port section");
            if let Some(span) = section.heading.clone() {
                panel.line(ui, span);
            }
        });
        let Some(_) = section.heading else {
            ui.label("Select the first port of a new section and enter its heading.");
            return None;
        };
        let key = format!("#{i}");
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut self.section, "Heading", 174.);
            if action(
                ui,
                panel.palette,
                "Rename",
                plain(&self.section) && self.section.trim() != &s[section.title.clone()],
            ) {
                next = section.rename(s, &self.section);
            }
        });
        ui.separator();
        if let Some(color) = drawing::paint_picker(ui, "Fill", &s[section.class.clone()], FILLS) {
            next = Some(replace(s, section.class.clone(), &color));
        }
        ui.weak("Adding a port here places it at the end of the section.");
        ui.separator();
        if ui
            .add(
                ButtonRole::Secondary
                    .button("Remove heading", panel.palette)
                    .compact(),
            )
            .on_hover_text("Keep the pins and merge into the preceding section")
            .clicked()
        {
            return Some((section.merge(s)?, String::new()));
        }
        next.map(|s| (s, key))
    }
}
