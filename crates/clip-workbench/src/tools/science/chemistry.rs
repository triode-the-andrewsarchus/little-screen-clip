//! Element reference and formula calculator. Numeric data provenance is in SOURCES.md.
use super::{accent, field, value, view};
use egui::{Align2, Color32, FontId, Rect, RichText, Sense, Ui, vec2};
use std::{collections::BTreeMap, sync::LazyLock};

mod compare;
mod envelope;
mod explorer;
mod formula;
mod layouts;
mod maps;
pub(super) mod nuclides;
mod orbitals;
mod phase;
mod reaction;
mod solution;
mod spectra;

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq, Hash)]
enum Inspector {
    #[default]
    Data,
    Spectrum,
    Shells,
    Isotopes,
    Compare,
}

struct Element {
    symbol: &'static str,
    name: &'static str,
    mass: &'static str,
    family: &'static str,
    state: &'static str,
    orbitals: &'static str,
    properties: [&'static str; 7],
}

static ELEMENTS: LazyLock<Vec<Element>> = LazyLock::new(|| {
    include_str!("elements.tsv")
        .lines()
        .map(|line| {
            let mut fields = line.split('\t');
            Element {
                symbol: fields.next().unwrap(),
                name: fields.next().unwrap(),
                mass: fields.next().unwrap(),
                family: fields.next().unwrap(),
                state: fields.next().unwrap(),
                orbitals: fields.next().unwrap(),
                properties: std::array::from_fn(|_| fields.next().unwrap_or("")),
            }
        })
        .collect()
});

const FAMILIES: [(&str, [u8; 3]); 10] = [
    ("Alkali metal", [235, 124, 105]),
    ("Alkaline earth metal", [237, 178, 86]),
    ("Transition metal", [104, 164, 230]),
    ("Post-transition metal", [131, 181, 174]),
    ("Metalloid", [175, 150, 231]),
    ("Nonmetal", [126, 202, 132]),
    ("Halogen", [202, 200, 91]),
    ("Noble gas", [79, 197, 220]),
    ("Lanthanide", [233, 140, 189]),
    ("Actinide", [201, 135, 115]),
];

impl Element {
    fn weight(&self) -> f64 {
        self.mass.parse().unwrap()
    }
    fn color(&self) -> Color32 {
        let [r, g, b] = FAMILIES
            .iter()
            .find(|(name, _)| *name == self.family)
            .unwrap()
            .1;
        Color32::from_rgb(r, g, b)
    }

    fn matches(&self, query: &str, z: usize) -> bool {
        query.is_empty()
            || self.symbol.to_ascii_lowercase() == query
            || self.name.to_ascii_lowercase().contains(query)
            || self.family.to_ascii_lowercase().contains(query)
            || z.to_string() == query
    }
}

// Group and period. The two f-block rows sit under groups 3–17.
fn cell(z: usize) -> (usize, usize) {
    match z {
        1 => (1, 1),
        2 => (18, 1),
        3..=4 => (z - 2, 2),
        5..=10 => (z + 8, 2),
        11..=12 => (z - 10, 3),
        13..=18 => (z, 3),
        19..=36 => (z - 18, 4),
        37..=54 => (z - 36, 5),
        55..=56 => (z - 54, 6),
        57..=71 => (z - 54, 8),
        72..=86 => (z - 68, 6),
        87..=88 => (z - 86, 7),
        89..=103 => (z - 86, 9),
        _ => (z - 100, 7),
    }
}

fn isotope(z: usize) -> bool {
    matches!(z,43|61|84..=89|93..)
}

pub(super) struct Chemistry {
    explorer: explorer::Explorer,
    query: String,
    atom: usize,
    input: String,
    amount: f64,
    moles: bool,
    reaction: reaction::Balance,
    solution: solution::Solution,
    balancing: bool,
    envelope: envelope::Preview,
}

impl Default for Chemistry {
    fn default() -> Self {
        Self {
            explorer: explorer::Explorer::default(),
            query: String::new(),
            atom: 6,
            input: "CuSO4·5H2O".into(),
            amount: 1.,
            moles: true,
            reaction: Default::default(),
            solution: Default::default(),
            balancing: false,
            envelope: Default::default(),
        }
    }
}

impl Chemistry {
    fn legend(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = 20.;
            ui.spacing_mut().button_padding.y = 2.;
            ui.spacing_mut().item_spacing.y = 2.;
            ui.spacing_mut().item_spacing.x = 4.;
            for (family, [r, g, b]) in FAMILIES {
                let entry = ui.selectable_label(
                    self.query == family,
                    RichText::new(format!("    {family}")).size(12.),
                );
                ui.painter().circle_filled(
                    entry.rect.left_center() + vec2(7., 0.),
                    4.,
                    Color32::from_rgb(r, g, b),
                );
                if entry.clicked() {
                    self.query = if self.query == family {
                        String::new()
                    } else {
                        family.into()
                    };
                }
            }
        });
    }

    fn details(&mut self, ui: &mut Ui) {
        let e = &ELEMENTS[self.atom - 1];
        ui.horizontal(|ui| {
            let (tile, _) = ui.allocate_exact_size(vec2(58., 58.), Sense::hover());
            ui.painter().rect_filled(tile, 6., e.color());
            ui.painter().text(
                tile.center(),
                Align2::CENTER_CENTER,
                e.symbol,
                FontId::proportional(29.),
                Color32::from_gray(20),
            );
            ui.vertical(|ui| {
                ui.heading(format!("{} · {}", self.atom, e.name));
                let (group, row) = cell(self.atom);
                let position = if row > 7 {
                    format!("Period {}", row - 2)
                } else {
                    format!("Group {group} · Period {row}")
                };
                ui.label(
                    RichText::new(format!("{} · {position}", e.family))
                        .weak()
                        .size(13.),
                );
            });
        });
        self.navigation(ui);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            ui.spacing_mut().button_padding.x = 4.;
            for (tab, name) in [
                (Inspector::Data, "Data"),
                (Inspector::Spectrum, "Spectra"),
                (Inspector::Shells, "Shells"),
                (Inspector::Isotopes, "Isotopes"),
                (Inspector::Compare, "Compare"),
            ] {
                ui.selectable_value(&mut self.explorer.inspector, tab, name);
            }
        });
        let id = ui.make_persistent_id(("element-properties", self.explorer.inspector));
        let changed = ui.data_mut(|d| {
            let last = d.get_temp_mut_or_default::<usize>(id);
            std::mem::replace(last, self.atom) != self.atom
        });
        let height = (ui.clip_rect().bottom() - ui.cursor().top() - 16.).max(240.);
        let mut area = egui::ScrollArea::vertical()
            .id_salt(id)
            .auto_shrink([false, true])
            .max_height(height);
        if changed {
            area = area.vertical_scroll_offset(0.);
        }
        area.show(ui, |ui| match self.explorer.inspector {
            Inspector::Data => {
                let e = &ELEMENTS[self.atom - 1];
                phase::show(ui, e, &mut self.explorer.colors);
                ui.separator();
                self.properties(ui, e);
                maps::more(ui, self.atom);
            }
            Inspector::Spectrum => self.explorer.spectra.show(ui, self.atom),
            Inspector::Shells => self.explorer.orbitals.show(ui, self.atom),
            Inspector::Isotopes => {
                if let Some(to) = self.explorer.nuclides.show(ui, self.atom) {
                    self.atom = to;
                    self.query.clear();
                }
            }
            Inspector::Compare => compare::show(
                ui,
                self.atom,
                &mut self.explorer.partner,
                self.explorer.hovered,
            ),
        });
    }

    fn properties(&self, ui: &mut Ui, e: &Element) {
        value(
            ui,
            if isotope(self.atom) {
                "Isotope mass"
            } else {
                "Atomic mass"
            },
            format!("{} u", e.mass),
        );
        value(ui, "Standard state", e.state);
        if matches!(e.symbol, "C" | "As") {
            value(ui, "Sublimation", format!("{} K", e.properties[5]));
        } else {
            for (i, label) in [(4, "Melting point"), (5, "Boiling point")] {
                if !e.properties[i].is_empty() && !(e.symbol == "He" && i == 4) {
                    value(ui, label, format!("{} K", e.properties[i]));
                }
            }
        }
        ui.separator();
        value(ui, "Configuration", e.orbitals);
        for (s, (label, unit)) in e.properties[..4].iter().chain(&e.properties[6..]).zip([
            ("Electronegativity", ""),
            ("Radius", "pm"),
            ("Ionization", "eV"),
            ("Oxidation states", ""),
            ("Density", "g/cm³"),
        ]) {
            if !s.is_empty() {
                value(ui, label, format!("{s} {unit}").trim_end());
            }
        }
    }

    pub(super) fn formula(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.balancing, false, "Formula & solutions");
            ui.selectable_value(&mut self.balancing, true, "Balance equation");
        });
        if self.balancing {
            return self.reaction.show(ui);
        }

        ui.horizontal_wrapped(|ui| {
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.input)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(330.)
                    .char_limit(1024)
                    .hint_text("Chemical formula"),
            );
            if response.changed() && self.input.contains('.') {
                self.input = self.input.replace('.', "·");
            }
            ui.weak("Neutral formulas · parentheses and brackets · type . for a hydrate dot (·)");
        });
        ui.separator();
        let atoms = match formula::parse(&self.input) {
            Ok(a) => a,
            Err(e) => {
                ui.colored_label(ui.visuals().warn_fg_color, e);
                return;
            }
        };
        let molar: f64 = atoms
            .iter()
            .map(|(&z, &n)| ELEMENTS[z - 1].weight() * n as f64)
            .sum();
        let display = format!("{molar:.6}");
        let display = display.trim_end_matches('0').trim_end_matches('.');
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("{display} g/mol"))
                    .size(26.)
                    .color(accent(ui)),
            );
            view::copy(ui, "Copy mass", display);
            ui.weak(format!(
                "{} atoms · {} elements",
                atoms.values().sum::<u64>(),
                atoms.len()
            ));
        });
        ui.add_space(8.);
        view::panel(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.moles, true, "From moles");
                ui.selectable_value(&mut self.moles, false, "From grams");
                field(
                    ui,
                    "",
                    &mut self.amount,
                    0.0..=1e12,
                    if self.moles { "mol" } else { "g" },
                    0.01,
                );
                let moles = if self.moles {
                    self.amount
                } else {
                    self.amount / molar
                };
                value(
                    ui,
                    "=",
                    if self.moles {
                        format!("{:.6} g", moles * molar)
                    } else {
                        format!("{moles:.8} mol")
                    },
                );
                value(
                    ui,
                    "Formula units",
                    format!("{:.6e}", moles * 6.02214076e23),
                );
            })
            .inner
        });
        ui.add_space(12.);
        if ui.available_width() > 820. {
            ui.columns(2, |cols| {
                self.solution.show(&mut cols[0], molar);
                self.envelope.show(&mut cols[1], &atoms, molar);
            });
        } else {
            self.solution.show(ui, molar);
            self.envelope.show(ui, &atoms, molar);
        }
        ui.add_space(10.);
        composition(ui, &atoms, molar);
        if atoms.keys().copied().any(isotope) {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Includes a PubChem isotope mass for an element without a standard atomic weight.",
            );
        }
    }
}

fn composition(ui: &mut Ui, atoms: &BTreeMap<usize, u64>, molar: f64) {
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 39.), Sense::hover());
    let mut x = bar.left();
    let mut parts: Vec<_> = atoms
        .iter()
        .map(|(&z, &n)| (z, n, ELEMENTS[z - 1].weight() * n as f64))
        .collect();
    parts.sort_by(|a, b| b.2.total_cmp(&a.2));
    for (i, &(z, _, mass)) in parts.iter().enumerate() {
        let width = bar.width() * (mass / molar) as f32;
        let segment = Rect::from_min_size(egui::pos2(x, bar.top()), vec2(width, bar.height()));
        let element = &ELEMENTS[z - 1];
        let response = ui
            .interact(segment, ui.scope_id().with(("share", z)), Sense::click())
            .on_hover_text(format!(
                "{} · {:.3}% of mass · click to copy share",
                element.name,
                100. * mass / molar
            ));
        if response.clicked() {
            ui.ctx().copy_text(format!("{:.6}", 100. * mass / molar));
        }
        ui.painter().rect_filled(segment, 0., tone(i));
        if width > 32. {
            let label = if width > 108. {
                format!("{}   {:.1}%", element.symbol, 100. * mass / molar)
            } else {
                element.symbol.into()
            };
            ui.painter().text(
                segment.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(16.),
                Color32::from_gray(18),
            );
        }
        x += width;
    }
    ui.add_space(8.);
    egui::Grid::new("composition")
        .striped(true)
        .min_col_width((ui.available_width() / 5.6).max(60.))
        .show(ui, |ui| {
            for head in ["Element", "Atoms", "Mass (u)", "Share", ""] {
                ui.strong(head);
            }
            ui.end_row();
            for (i, (z, n, mass)) in parts.into_iter().enumerate() {
                let e = &ELEMENTS[z - 1];
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(14., 14.), Sense::hover());
                    ui.painter().rect_filled(r, 3., tone(i));
                    ui.label(format!("{} · {}", e.symbol, e.name));
                });
                ui.monospace(n.to_string());
                ui.monospace(format!("{mass:.6}"));
                ui.monospace(format!("{:.3}%", 100. * mass / molar));
                view::copy(ui, "Copy %", &format!("{:.6}", 100. * mass / molar));
                ui.end_row();
            }
        });
}
fn tone(z: usize) -> Color32 {
    egui::ecolor::Hsva::new((z as f32 * 0.618_034).fract(), 0.55, 0.89, 1.).into()
}

#[test]
fn table_has_unique_cells_and_known_families() {
    let mut cells = std::collections::HashSet::new();
    assert_eq!(ELEMENTS.len(), 118);
    for (i, e) in ELEMENTS.iter().enumerate() {
        assert!(cells.insert(cell(i + 1)));
        assert!(e.weight() > 0.);
        e.color();
    }
}
