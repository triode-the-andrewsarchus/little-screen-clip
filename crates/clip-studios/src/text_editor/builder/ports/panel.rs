use super::*;
use crate::text_editor::FILLS;
use clip_ui::{buttons::selection_button, icons::Icon};
use drawing::Inspector;
use egui::{Key, Modifiers};
mod outline;
mod parameters;
mod pins;

type Draft = Option<(String, String)>;

impl Section {
    pub(super) fn label<'a>(&self, s: &'a str) -> &'a str {
        let title = &s[self.title.clone()];
        if !title.is_empty() {
            title
        } else if self.heading.is_some() {
            &s[self.class.clone()]
        } else {
            "Ports"
        }
    }
}

impl Page {
    fn parameter_label(&self) -> &'static str {
        if self.vhdl { "Generic" } else { "Parameter" }
    }
}

impl Ports {
    fn chooser(&mut self, ui: &mut Ui, view: &mut View, width: f32) {
        let page = self.page();
        if width >= 550. {
            ui.weak(if page.vhdl { "VHDL" } else { "Verilog" });
        }
        let name = short(&page.name, if width >= 670. { 19 } else { 12 });
        if self.pages.len() > 1 {
            let mut choice = self.current;
            egui::ComboBox::from_id_salt("hdl_interface")
                .selected_text(name)
                .show_ui(ui, |ui| {
                    for (i, part) in self.pages.iter().enumerate() {
                        ui.selectable_value(&mut choice, i, format!("{}   {}", i + 1, part.name));
                    }
                });
            if choice != self.current {
                self.choose(choice);
                view.reset();
            }
        } else if width >= 496. {
            ui.strong(name).on_hover_text(&page.name);
        }
    }

    pub(super) fn toolbar(&mut self, ui: &mut Ui, view: &mut View, p: &AppPalette, s: &str) {
        let width = ui.available_width();
        let mut find =
            ui.is_enabled() && ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::F));
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            if width < 670. {
                ui.spacing_mut().item_spacing.x = 4.
            }
            self.chooser(ui, view, width);
            if width >= 550. {
                ui.separator();
            }
            let param = self.page().parameter_label();
            for (target, name, hint) in [
                (
                    Target::New,
                    "Port",
                    "Insert a pin after the selection · Insert",
                ),
                (Target::Bundle, "Bundle", "Add a group of related signals"),
                (
                    Target::NewParameter,
                    param,
                    "Define a width and optionally link a pin",
                ),
            ] {
                let icon = (width >= 620.).then_some(Icon::Plus);
                let label = if width < 580. && name == "Parameter" {
                    "Param"
                } else {
                    name
                };
                let button = selection_button(icon, label, self.selected == Some(target), p);
                if ui.add(button).on_hover_text(hint).clicked() {
                    self.create(s, target);
                }
            }
            let label = if width >= 590. { "Outline" } else { "" };
            let outline = selection_button(Some(Icon::Search), label, self.selected.is_none(), p);
            find |= ui
                .add(outline)
                .on_hover_text("Outline and search · Ctrl+F")
                .clicked();
            if width >= 620. {
                ui.separator();
            }
            view.controls(ui, p);
        });
        if find {
            self.select(s, None);
            self.focus = true;
        }
    }

    pub fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let page = &self.pages[self.current];
        let draft = match self.selected {
            None => {
                self.outline(ui, panel);
                None
            }
            Some(Target::Pin(i)) => self.pin(ui, panel, i),
            Some(Target::New) => self.form.new_port(ui, panel, page, &mut self.focus),
            Some(Target::NewParameter) => self.new_parameter(ui, panel),
            Some(Target::Bundle) => self.form.bundle_panel(ui, panel, page, &mut self.focus),
            Some(Target::Parameter(i)) => self.parameter(ui, panel, i),
            Some(Target::Section(i)) => self.form.section(ui, panel, page, i, &mut self.focus),
        };
        let (text, key) = draft?;
        self.request(panel.view, &key);
        panel.view.reset();
        Some(text)
    }
}

impl Form {
    fn section(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        page: &Page,
        i: usize,
        focus: &mut bool,
    ) -> Draft {
        let s = panel.source;
        let section = &page.sections[i];
        ui.horizontal_wrapped(|ui| {
            ui.strong("Port section");
            if let Some(span) = section.heading.clone() {
                panel.line(ui, span);
            }
        });
        if section.heading.is_none() {
            ui.label("Select the first port of a new section and enter its heading.");
            return None;
        }
        let key = format!("#{i}");
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            let enter = text_field(ui, &mut self.section, "Heading", focus, 174., 96);
            let valid = plain(&self.section) && self.section.trim() != &s[section.title.clone()];
            if action(ui, panel.palette, "Rename", valid) || enter && valid {
                next = section.rename(s, &self.section);
            }
        });
        ui.separator();
        if let Some(color) = drawing::paint_picker(ui, "Fill", &s[section.class.clone()], FILLS) {
            next = Some(replace(s, section.class.clone(), &color));
        }
        ui.separator();
        let mut exchange = None;
        ui.horizontal_wrapped(|ui| {
            for (icon, other, hint) in [
                (
                    Icon::ArrowUp,
                    i.checked_sub(1),
                    "Swap with preceding section",
                ),
                (Icon::ArrowDown, Some(i + 1), "Swap with next section"),
            ] {
                let movable =
                    other.is_some_and(|j| page.block(s, j).is_some()) && page.block(s, i).is_some();
                let button = ButtonRole::Secondary
                    .button_with_icon(Some(icon), "", panel.palette)
                    .compact();
                if ui
                    .add_enabled(movable, button)
                    .on_hover_text(hint)
                    .clicked()
                {
                    exchange = other;
                }
            }
            let button = ButtonRole::Secondary
                .button("Remove heading", panel.palette)
                .compact();
            if ui
                .add(button)
                .on_hover_text("Keep these pins and merge into the preceding section")
                .clicked()
            {
                next = section.merge(s);
            }
        });
        ui.weak("Drag this heading onto another to swap whole sections. New ports go at the end of the selected section.");
        if let Some(j) = exchange {
            return Some((page.exchange_sections(s, i, j)?, format!("#{j}")));
        }
        next.map(|s| (s, key))
    }
}
