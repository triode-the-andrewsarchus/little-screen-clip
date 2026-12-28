//! NIST CODATA 2022, see SOURCES.md.
use super::{accent, value, view};
use egui::{RichText, Ui};

#[derive(Default)]
pub(super) struct Constants {
    query: String,
    selected: Option<usize>,
    saved: Vec<usize>,
    reveal: bool,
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
    /// Prefer the named constant to a derived quantity such as its molar form.
    fn rank(self, query: &str) -> Option<u8> {
        let name = self.name.to_ascii_lowercase();
        if name == query {
            Some(0)
        } else if name.starts_with(query) {
            Some(1)
        } else if self.unit.eq_ignore_ascii_case(query) {
            Some(2)
        } else if name.contains(query) {
            Some(3)
        } else {
            self.unit.to_ascii_lowercase().contains(query).then_some(4)
        }
    }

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
        ui.horizontal(|ui| {
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Search names or units")
                    .desired_width((ui.available_width() - 90.).max(120.)),
            );
            if response.changed() {
                self.reveal = true;
                if !self.query.trim().is_empty() {
                    self.selected = None;
                }
            }
            if !self.query.is_empty() && ui.button("Clear").clicked() {
                self.query.clear();
                self.reveal = true;
                response.request_focus();
            }
        });
        ui.separator();
    }
    fn matches(query: &str) -> Vec<usize> {
        if query.is_empty() {
            return (0..ENTRIES.len()).collect();
        }
        let mut hits: Vec<_> = ENTRIES
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| Some((entry.rank(query)?, i)))
            .collect();
        hits.sort_unstable();
        hits.into_iter().map(|(_, id)| id).collect()
    }
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32, insert: &mut Option<String>) {
        self.search(ui);
        let query = self.query.trim().to_ascii_lowercase();
        let matches = Self::matches(&query);
        let Some(&first) = matches.first() else {
            ui.label("No matching constants. Try a shorter name or unit.");
            return;
        };
        let reveal = std::mem::take(&mut self.reveal) || self.selected.is_none();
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
            let viewport = (height - 91.).max(212.).min(list.available_height());
            let mut scroll = egui::ScrollArea::vertical()
                .id_salt("constant_list")
                .max_height(viewport);
            if reveal {
                let row = matches.iter().position(|&id| id == selected).unwrap_or(0);
                let stride = row_height + list.spacing().item_spacing.y;
                let offset = row as f32 * stride - (viewport - row_height) * 0.5;
                scroll = scroll.vertical_scroll_offset(offset.max(0.));
            }
            scroll.show_rows(list, row_height, matches.len(), |ui, rows| {
                for i in rows {
                    let id = matches[i];
                    let name = ENTRIES[id].name;
                    if ui
                        .add(egui::Button::selectable(selected == id, name).truncate())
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
                            self.reveal = true;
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

#[test]
fn direct_matches_lead_the_list_and_clearing_keeps_the_selected_row_visible() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut h = Harness::builder()
        .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
        .with_size([1100., 650.])
        .build_ui_state(
            |ui, constants: &mut Constants| constants.show(ui, 650., &mut None),
            Constants {
                query: "Planck".into(),
                ..Default::default()
            },
        );
    assert_eq!(ENTRIES[h.state().selected.unwrap()].name, "Planck constant");
    h.get_by_label("Planck mass").click();
    h.run();
    h.get_by_label("Clear").click();
    h.run();
    assert_eq!(ENTRIES[h.state().selected.unwrap()].name, "Planck mass");
    assert!(h.get_all_by_label("Planck mass").any(|node| {
        let rect = node.rect();
        rect.left() < 550. && rect.top() > 0. && rect.bottom() <= 650.
    }));
}

#[test]
fn selected_result_keeps_the_theme_fill_without_hover() {
    use little_clip_core::{config::WorkbenchAppearance, palette::AppPalette};
    for mode in [WorkbenchAppearance::Dark, WorkbenchAppearance::Light] {
        let ctx = egui::Context::default();
        crate::ui_appearance::apply_visuals(&ctx, &AppPalette::for_appearance(mode));
        let fill = ctx.global_style().visuals.selection.bg_fill;
        for width in [1160., 1670.] {
            let mut constants = Constants {
                query: "Planck constant".into(),
                ..Default::default()
            };
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 550.),
                )),
                ..Default::default()
            };
            let output = clip_ui::test_support::run_ui(&ctx, input, |ui| {
                constants.show(ui, 550., &mut None)
            });
            // The detail panel also uses selection colors. Check only the list.
            assert!(output.shapes.iter().any(|item| {
                matches!(&item.shape,egui::Shape::Rect(rect)
                if rect.fill==fill && rect.rect.right()<width/2.)
            }));
        }
    }
}
