//! NIST CODATA 2022, see SOURCES.md.
use super::{accent, value};
use egui::{RichText, Ui};

#[derive(Default)]
pub(super) struct Constants {
    query: String,
    selected: Option<usize>,
}

#[derive(Clone, Copy)]
struct Entry {
    name: &'static str,
    value: &'static str,
    uncertainty: &'static str,
    unit: &'static str,
}

static ENTRIES: std::sync::LazyLock<Vec<Entry>> = std::sync::LazyLock::new(|| {
    include_str!("constants.tsv")
        .lines()
        .map(|line| {
            let mut c = line.split('\t');
            Entry {
                name: c.next().unwrap(),
                value: c.next().unwrap(),
                uncertainty: c.next().unwrap(),
                unit: c.next().unwrap_or(""),
            }
        })
        .collect()
});

impl Entry {
    fn number(self) -> String {
        self.value.replace("...", "")
    }

    fn expression(self) -> String {
        let n = self.number();
        if let Some((base, power)) = n.split_once('e') {
            format!("({base}*10^({power}))")
        } else {
            format!("({n})")
        }
    }
}

impl Constants {
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32, insert: &mut Option<String>) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Search names or units")
                    .desired_width(240.),
            );
            for filter in ["All", "Planck", "electron", "Boltzmann", "gravity", "light"] {
                if ui.button(filter).clicked() {
                    self.query = if filter == "All" {
                        String::new()
                    } else {
                        filter.into()
                    };
                    self.selected = None;
                }
            }
        });
        ui.separator();
        let query = self.query.trim().to_ascii_lowercase();
        let matches: Vec<_> = ENTRIES
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                query.is_empty()
                    || entry.name.to_ascii_lowercase().contains(&query)
                    || entry.unit.to_ascii_lowercase().contains(&query)
            })
            .map(|(i, _)| i)
            .collect();
        let Some(&first) = matches.first() else {
            ui.label("No matching constants. Try a shorter name or unit.");
            return;
        };
        let mut selected = self
            .selected
            .filter(|i| matches.contains(i))
            .unwrap_or_else(|| {
                if query.is_empty() {
                    ENTRIES
                        .iter()
                        .position(|e| e.name == "speed of light in vacuum")
                        .unwrap_or(first)
                } else {
                    first
                }
            });
        ui.columns(2, |cols| {
            let list = &mut cols[0];
            list.weak(format!("{} results · NIST CODATA 2022", matches.len()));
            let row_height = list.spacing().interact_size.y.max(28.);
            egui::ScrollArea::vertical().id_salt("constant_list")
                .max_height((height - 91.).max(212.))
                .show_rows(list, row_height, matches.len(), |ui, rows| {
                    for i in rows {
                        let id = matches[i];
                        let name = ENTRIES[id].name;
                        if ui.add_sized([ui.available_width(), row_height],
                            egui::Button::selectable(selected == id, name).truncate()
                            .frame_when_inactive(false)).on_hover_text(name).clicked() {
                            selected = id;
                        }
                    }
                });
            let ui = &mut cols[1];
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let entry = ENTRIES[selected];
                ui.heading(entry.name);
                ui.add_space(12.);
                ui.label(RichText::new(entry.value.replace("...", "…")).monospace().size(22.).color(accent(ui)));
                ui.label(if entry.unit.is_empty() { "Dimensionless" } else { entry.unit });
                ui.add_space(14.);
                value(ui, "Standard uncertainty", entry.uncertainty);
                if entry.value.contains("...") {
                    ui.weak("The published value continues beyond these digits. Copy and insert use the digits shown.");
                }
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Copy number").clicked() { ui.ctx().copy_text(entry.number()); }
                    if ui.button("Copy with unit").clicked() {
                        ui.ctx().copy_text(format!("{} {}",entry.number(),entry.unit).trim_end().to_string());
                    }
                    if ui.button("Use in Standard").on_hover_text("Insert the numeric value without units").clicked() {
                        *insert = Some(entry.expression());
                    }
                });
            });
        });
        self.selected = Some(selected);
    }
}

#[test]
fn every_constant_has_a_finite_numeric_form() {
    assert_eq!(ENTRIES.len(), 355);
    for c in ENTRIES.iter() {
        assert!(c.number().parse::<f64>().unwrap().is_finite(), "{}", c.name);
        assert!(!c.expression().contains("..."));
    }
    let h = ENTRIES
        .iter()
        .find(|e| e.name == "Planck constant")
        .unwrap();
    assert_eq!(h.expression(), "(6.62607015*10^(-34))");
}
