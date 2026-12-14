//! NIST CODATA 2022, see SOURCES.md.
use super::{accent, value, view};
use egui::{RichText, Ui};

#[derive(Default)]
pub(super) struct Constants {
    query: String,
    selected: Option<usize>,
    saved: Vec<usize>,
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

impl Entry {
    fn details(self, ui: &mut Ui, insert: &mut Option<String>) {
        view::panel(ui, |ui| {
            ui.set_width(ui.available_width());
            let entry = self;
            ui.heading(entry.name);
            ui.add_space(12.);
            ui.label(
                RichText::new(entry.value.replace("...", "…"))
                    .monospace()
                    .size(22.)
                    .color(accent(ui)),
            );
            ui.label(if entry.unit.is_empty() {
                "Dimensionless"
            } else {
                entry.unit
            });
            ui.add_space(14.);
            value(ui, "Standard uncertainty", entry.uncertainty);
            if entry.value.contains("...") {
                ui.weak("The published value continues beyond these digits. Copy and insert use the digits shown.");
            }
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if view::primary(ui, "Use in Standard", true) {
                    *insert = Some(entry.expression());
                }
                view::copy(ui, "Copy number", &entry.number());
                if !entry.unit.is_empty() {
                    view::copy(
                        ui,
                        "Copy with unit",
                        &format!("{} {}", entry.number(), entry.unit),
                    );
                }
            });
        });
    }
}
impl Constants {
    fn search(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Search names or units")
                    .desired_width(240.),
            );
            for filter in ["All", "Planck", "electron", "Boltzmann", "gravity", "light"] {
                if ui
                    .selectable_label(
                        if filter == "All" {
                            self.query.is_empty()
                        } else {
                            self.query == filter
                        },
                        filter,
                    )
                    .clicked()
                {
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
    }
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32, insert: &mut Option<String>) {
        self.search(ui);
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
            egui::ScrollArea::vertical()
                .id_salt(("constant_list", &self.query))
                .max_height((height - 91.).max(212.))
                .show_rows(list, row_height, matches.len(), |ui, rows| {
                    for i in rows {
                        let id = matches[i];
                        let name = ENTRIES[id].name;
                        if ui
                            .add(
                                egui::Button::selectable(selected == id, name)
                                    .truncate()
                                    .frame_when_inactive(false),
                            )
                            .on_hover_text(name)
                            .clicked()
                        {
                            selected = id;
                        }
                    }
                });
            let ui = &mut cols[1];
            ENTRIES[selected].details(ui, insert);
            ui.add_space(10.);
            view::heading(ui, "Pinned constants", |ui| {
                if self.saved.contains(&selected) {
                    if ui.button("Unpin").clicked() {
                        self.saved.retain(|i| *i != selected);
                    }
                } else if ui.button("Pin selected").clicked() {
                    self.saved.push(selected);
                }
            });
            if self.saved.is_empty() {
                ui.weak("Pin values here to compare them across searches.");
            }
            egui::ScrollArea::vertical()
                .max_height((height - 355.).max(130.))
                .show(ui, |ui| {
                    for &id in &self.saved {
                        let entry = ENTRIES[id];
                        if ui.selectable_label(selected == id, entry.name).clicked() {
                            self.query.clear();
                            selected = id;
                        }
                        ui.horizontal(|ui| {
                            ui.monospace(format!("{} {}", entry.value, entry.unit));
                            view::copy(ui, "Copy", &entry.number());
                        });
                    }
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
