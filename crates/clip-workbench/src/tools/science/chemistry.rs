//! Element reference and formula calculator. Numeric data provenance is in SOURCES.md.
use super::{accent, field, value, view};
use egui::{Align2, Color32, FontId, Rect, RichText, Sense, StrokeKind, Ui, vec2};
use std::{collections::BTreeMap, sync::LazyLock};

mod formula;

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
    query: String,
    atom: usize,
    input: String,
    amount: f64,
    moles: bool,
}

impl Default for Chemistry {
    fn default() -> Self {
        Self {
            query: String::new(),
            atom: 6,
            input: "CuSO4·5H2O".into(),
            amount: 1.,
            moles: true,
        }
    }
}

impl Chemistry {
    pub(super) fn elements(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .desired_width(270.)
                    .hint_text("Name, symbol, number or family"),
            );
            if ui.button("Clear").clicked() {
                self.query.clear();
            }
            ui.weak("PubChem · 118 elements");
        });
        let query = self.query.trim().to_ascii_lowercase();
        let found = ELEMENTS
            .iter()
            .enumerate()
            .position(|(i, e)| e.matches(&query, i + 1));
        if let Some(i) = found
            && !ELEMENTS[self.atom - 1].matches(&query, self.atom)
        {
            self.atom = i + 1;
        }
        if let Some(i) = ELEMENTS.iter().position(|e| {
            e.symbol.eq_ignore_ascii_case(&query) || e.name.eq_ignore_ascii_case(&query)
        }) {
            self.atom = i + 1;
        }
        ui.separator();
        if found.is_none() {
            ui.weak("No matching elements");
        }
        if ui.available_width() < 790. {
            self.table(ui, &query);
            self.details(ui);
        } else {
            ui.horizontal_top(|ui| {
                let w = (ui.available_width() * 0.68)
                    .min(1040.)
                    .min(((ui.clip_rect().height() - 152.) * 1.9).max(520.));
                ui.allocate_ui_with_layout(
                    vec2(w, 0.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| self.table(ui, &query),
                );
                ui.vertical(|ui| view::panel(ui, |ui| self.details(ui)));
            });
        }
    }

    fn table(&mut self, ui: &mut Ui, query: &str) {
        let step = (ui.available_width() - 18.) / 18.;
        let (bounds, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), step * 9.35 + 20.),
            Sense::hover(),
        );
        let place = |group: usize, row: usize| {
            let y = row as f32 - 1. + if row > 7 { 0.35 } else { 0. };
            bounds.min + vec2(18. + (group - 1) as f32 * step, 20. + y * step)
        };
        for i in 1..=18 {
            ui.painter().text(
                place(i, 1) + vec2(step * 0.5, -9.),
                Align2::CENTER_CENTER,
                i,
                FontId::proportional(12.),
                ui.visuals().weak_text_color(),
            );
        }
        for i in 1..=7 {
            ui.painter().text(
                place(1, i) + vec2(-9., step * 0.5),
                Align2::CENTER_CENTER,
                i,
                FontId::proportional(12.),
                ui.visuals().weak_text_color(),
            );
        }
        for (row, label) in [(6, "57–71"), (7, "89–103")] {
            ui.painter().text(
                place(3, row) + vec2(step * 0.5, step * 0.5),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional((step * 0.24).min(12.)),
                ui.visuals().weak_text_color(),
            );
        }
        for (i, e) in ELEMENTS.iter().enumerate() {
            let z = i + 1;
            let (g, p) = cell(z);
            let r = Rect::from_min_size(place(g, p), vec2(step, step)).shrink(1.);
            let response = ui
                .interact(r, ui.scope_id().with(z), Sense::click())
                .on_hover_text(format!("{z} · {}\n{} u · {}", e.name, e.mass, e.family));
            if response.clicked() {
                self.atom = z;
                self.query.clear();
            }
            let enabled = e.matches(query, z);
            let fill = e
                .color()
                .lerp_to_gamma(ui.visuals().panel_fill, if enabled { 0.10 } else { 0.82 });
            ui.painter().rect_filled(r, 4., fill);
            if response.hovered() || z == self.atom {
                ui.painter().rect_stroke(
                    r,
                    4.,
                    (2.5, ui.visuals().text_color()),
                    StrokeKind::Inside,
                );
            }
            let ink = if enabled {
                Color32::from_gray(20)
            } else {
                ui.visuals().weak_text_color()
            };
            let y = if step >= 33. { step * 0.1 } else { 0. };
            if step >= 33. {
                ui.painter().text(
                    r.left_top() + vec2(4., 2.),
                    Align2::LEFT_TOP,
                    z,
                    FontId::proportional(10.),
                    ink,
                );
            }
            ui.painter().text(
                r.center() + vec2(0., y),
                Align2::CENTER_CENTER,
                e.symbol,
                FontId::proportional((step * 0.45).min(22.)),
                ink,
            );
        }
        self.legend(ui);
    }
    fn legend(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = 20.;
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

    fn details(&self, ui: &mut Ui) {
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
                ui.weak(e.family);
            });
        });
        ui.separator();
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
        value(ui, "Configuration", e.orbitals);
        ui.separator();
        for (s, (label, unit)) in e.properties.iter().zip([
            ("Electronegativity", ""),
            ("Radius", "pm"),
            ("Ionization", "eV"),
            ("Oxidation states", ""),
            ("Melting point", "K"),
            ("Boiling point", "K"),
            ("Density", "g/cm³"),
        ]) {
            if !s.is_empty() {
                value(ui, label, format!("{s} {unit}").trim_end());
            }
        }
        view::copy(ui, "Copy symbol", e.symbol);
    }

    pub(super) fn formula(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.input)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(330.)
                    .char_limit(1024)
                    .hint_text("Chemical formula"),
            );
            for example in ["H₂O", "C₆H₁₂O₆", "Ca(OH)2", "CuSO4·5H2O", "K4[Fe(CN)6]"] {
                if ui.button(example).clicked() {
                    self.input = example.into();
                }
            }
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
        composition(ui, &atoms, molar);
        if atoms.keys().copied().any(isotope) {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Includes a PubChem isotope mass for an element without a standard atomic weight.",
            );
        }
        ui.weak("Neutral formulas · parentheses and brackets · use a middle dot for hydrates");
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
