//! Conserve atoms and charge in an exact integer reaction. Positive input
//! quantities set the maximum reaction extent independently of the solver.
use super::{ELEMENTS, Ui, accent, formula, view};
use crate::tools::cache::Cache;
use num_bigint::BigInt;
use num_integer::Integer;
use num_rational::BigRational as Q;
use num_traits::{One, ToPrimitive, Zero};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicBool, Ordering},
};

struct Species {
    name: String,
    charge: i32,
    atoms: BTreeMap<usize, u64>,
    mass: f64,
}
fn charge(text: &str) -> Result<(&str, i32), String> {
    let sign = if text.ends_with('+') {
        1
    } else if text.ends_with('-') {
        -1
    } else {
        return Ok((text, 0));
    };
    let raw = &text[..text.len() - 1];
    let (core, n) = if let Some(pair) = raw.rsplit_once('^') {
        pair
    } else {
        let name = raw.trim_end_matches(|c: char| c.is_ascii_digit());
        // Fe3+ is a monatomic cation, whereas NH4+ has four H atoms.
        if ELEMENTS.iter().any(|e| e.symbol == name) {
            (name, &raw[name.len()..])
        } else {
            (raw, "")
        }
    };
    let magnitude = if n.is_empty() {
        1
    } else {
        n.parse::<i32>()
            .ok()
            .filter(|n| (1..=999).contains(n))
            .ok_or("Write the charge as ^2+ or ^3-")?
    };
    Ok((core, sign * magnitude))
}
impl Species {
    fn parse(text: &str) -> Result<Self, String> {
        let name = text
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .to_string();
        let (core, charge) = charge(&name)?;
        let atoms = if core == "e" && charge == -1 {
            BTreeMap::new()
        } else {
            formula::parse(core).map_err(|e| format!("{name} · {e}"))?
        };
        let mass = atoms
            .iter()
            .map(|(&z, &n)| ELEMENTS[z - 1].weight() * n as f64)
            .sum();
        Ok(Self {
            name,
            charge,
            atoms,
            mass,
        })
    }
}
fn side(s: &str) -> Result<Vec<Species>, String> {
    let s = s.split_whitespace().collect::<String>();
    let mut pos = 0;
    let mut out = vec![];
    for (i, _) in s.match_indices('+') {
        if i + 1 < s.len() && !s[i + 1..].starts_with('+') {
            out.push(Species::parse(&s[pos..i])?);
            pos = i + 1;
        }
    }
    out.push(Species::parse(&s[pos..])?);
    Ok(out)
}
struct Reaction {
    species: Vec<Species>,
    split: usize,
    coefficients: Vec<u64>,
}
fn balance(text: String, cancel: &AtomicBool) -> Result<Reaction, String> {
    let clean = text
        .replace(['→', '⟶'], "->")
        .replace('−', "-")
        .replace("=>", "->")
        .replace('=', "->");
    let (a, b) = clean
        .split_once("->")
        .ok_or("Separate the two sides with -> or =")?;
    let mut species = side(a)?;
    let split = species.len();
    species.extend(side(b)?);
    if species.len() > 24 {
        return Err("Use at most 24 species in a reaction.".into());
    }
    let mut rows: BTreeSet<_> = species
        .iter()
        .flat_map(|s| s.atoms.keys().copied())
        .collect();
    rows.insert(0); // charge
    let matrix = rows
        .into_iter()
        .map(|z| {
            species
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let n = if z == 0 {
                        BigInt::from(s.charge)
                    } else {
                        BigInt::from(*s.atoms.get(&z).unwrap_or(&0))
                    };
                    Q::from_integer(if i < split { n } else { -n })
                })
                .collect()
        })
        .collect();
    let coefficients = nullspace(matrix, cancel)?;
    Ok(Reaction {
        species,
        split,
        coefficients,
    })
}
fn nullspace(mut matrix: Vec<Vec<Q>>, cancel: &AtomicBool) -> Result<Vec<u64>, String> {
    let n = matrix[0].len();
    let mut pivots = vec![];
    for col in 0..n {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let k = pivots.len();
        let Some(index) = (k..matrix.len()).find(|&r| !matrix[r][col].is_zero()) else {
            continue;
        };
        matrix.swap(k, index);
        let scale = matrix[k][col].clone();
        for a in &mut matrix[k][col..] {
            *a /= &scale;
        }
        let pivot = matrix[k].clone();
        for (i, row) in matrix.iter_mut().enumerate() {
            if i == k || row[col].is_zero() {
                continue;
            }
            let factor = row[col].clone();
            for j in col..n {
                row[j] -= &pivot[j] * &factor;
            }
        }
        pivots.push(col);
    }
    if pivots.len() == n {
        return Err("Cannot conserve both atoms and charge. Check for missing species.".into());
    }
    if pivots.len() + 1 != n {
        return Err("Several independent balances are possible. Split the reaction or remove spectator species.".into());
    }
    let free = (0..n).find(|j| !pivots.contains(j)).unwrap();
    let mut solution = vec![Q::one(); n];
    for (i, j) in pivots.into_iter().enumerate() {
        solution[j] = -matrix[i][free].clone();
    }
    let lcm = solution.iter().fold(BigInt::one(), |d, v| d.lcm(v.denom()));
    solution
        .iter()
        .map(|x| {
            let coeff = x.numer() * (&lcm / x.denom());
            coeff.to_u64().filter(|n| *n > 0).ok_or_else(|| {
                "No positive balance fits these sides within 64-bit coefficients.".into()
            })
        })
        .collect()
}

struct Amount {
    mol: f64,
    grams: bool,
}
pub(super) struct Balance {
    text: String,
    cache: Cache<String, Reaction>,
    inputs: BTreeMap<String, Amount>,
}
impl Default for Balance {
    fn default() -> Self {
        Self {
            text: "Fe2O3 + CO -> Fe + CO2".into(),
            cache: Default::default(),
            inputs: Default::default(),
        }
    }
}
fn compact(n: f64) -> String {
    if n != 0. && !(0.0001..1e7).contains(&n) {
        format!("{n:.5e}")
    } else {
        format!("{n:.6}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}
impl Reaction {
    fn equation(&self) -> String {
        let terms: Vec<_> = self
            .species
            .iter()
            .zip(&self.coefficients)
            .map(|(s, &c)| {
                if c == 1 {
                    s.name.clone()
                } else {
                    format!("{c} {}", s.name)
                }
            })
            .collect();
        format!(
            "{} → {}",
            terms[..self.split].join(" + "),
            terms[self.split..].join(" + ")
        )
    }
    fn extent(&self, inputs: &BTreeMap<String, Amount>) -> f64 {
        self.species[..self.split]
            .iter()
            .zip(&self.coefficients)
            .map(|(s, &n)| inputs[&s.name].mol / n as f64)
            .fold(f64::INFINITY, f64::min)
    }
    fn amounts(&self, ui: &mut Ui, inputs: &mut BTreeMap<String, Amount>) {
        for s in &self.species[..self.split] {
            ui.horizontal_wrapped(|ui| {
                view::aligned(
                    ui,
                    142.,
                    30.,
                    egui::Label::new(egui::RichText::new(&s.name).monospace().strong()),
                );
                let amount = inputs.entry(s.name.clone()).or_insert(Amount {
                    mol: 1.,
                    grams: false,
                });
                let factor = if amount.grams { s.mass } else { 1. };
                let mut n = amount.mol * factor;
                if ui
                    .add(
                        egui::DragValue::new(&mut n)
                            .min_size(view::number_size(ui, "000000.000000"))
                            .range(0.0..=1e15)
                            .speed(0.01)
                            .max_decimals(9),
                    )
                    .changed()
                {
                    amount.mol = n / factor;
                }
                ui.selectable_value(&mut amount.grams, false, "mol");
                if s.mass > 0. {
                    ui.selectable_value(&mut amount.grams, true, "g");
                }
            });
        }
    }
    fn yield_table(&self, ui: &mut Ui, inputs: &BTreeMap<String, Amount>) {
        let extent = self.extent(inputs);
        egui::Grid::new("yield")
            .striped(true)
            .spacing(egui::vec2(20., 10.))
            .show(ui, |ui| {
                for col in [
                    "Species",
                    "Ratio",
                    "Amount (mol)",
                    "Mass (g)",
                    "Remaining (mol)",
                ] {
                    ui.weak(col);
                }
                ui.end_row();
                for (i, (s, &n)) in self.species.iter().zip(&self.coefficients).enumerate() {
                    if i == self.split {
                        ui.strong("Products");
                        ui.end_row();
                    }
                    let amount = n as f64 * extent;
                    ui.monospace(&s.name);
                    ui.label(n.to_string());
                    ui.monospace(compact(amount));
                    if s.mass > 0. {
                        ui.monospace(compact(amount * s.mass));
                    } else {
                        ui.weak("—");
                    }
                    if i < self.split {
                        let before = inputs[&s.name].mol;
                        if before - amount <= before.abs() * 1e-10 {
                            ui.colored_label(accent(ui), "Limiting");
                        } else {
                            ui.monospace(compact(before - amount));
                        }
                    }
                    ui.end_row();
                }
            });
    }
}
impl Balance {
    pub fn show(&mut self, ui: &mut Ui) {
        ui.add(
            egui::TextEdit::singleline(&mut self.text)
                .char_limit(1024)
                .font(egui::TextStyle::Monospace)
                .desired_width(f32::INFINITY)
                .hint_text("Reactants -> products"),
        );
        ui.weak("Use + between species. Write charges as Fe^3+, SO4^2- or e-. Include water and any counterions needed. Coefficients are recalculated.");
        let Some(r) = self.cache.get(ui, false, self.text.clone(), balance) else {
            return;
        };
        let equation = r.equation();
        ui.add_space(10.);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(&equation).color(accent(ui)).size(23.));
            view::copy(ui, "Copy equation", &equation);
        });
        ui.add_space(10.);
        let inputs = |ui: &mut Ui, values: &mut BTreeMap<String, Amount>| {
            view::panel(ui, |ui| {
                ui.strong("Available reactants");
                r.amounts(ui, values);
                let extent = r.extent(values);
                ui.separator();
                ui.weak("Fraction consumed");
                for (s, &n) in r.species[..r.split].iter().zip(&r.coefficients) {
                    let before = values[&s.name].mol;
                    let fraction = if before == 0. {
                        0.
                    } else {
                        (extent * n as f64 / before).clamp(0., 1.)
                    };
                    ui.horizontal(|ui| {
                        view::aligned(ui, 142., 24., egui::Label::new(&s.name));
                        ui.add(
                            egui::ProgressBar::new(fraction as f32)
                                .text(format!("{:.2}%", 100. * fraction)),
                        );
                    });
                }
            });
        };
        let results = |ui: &mut Ui, values: &BTreeMap<String, Amount>| {
            view::panel(ui, |ui| {
                ui.strong("Consumption and theoretical yield");
                ui.weak("Assumes complete conversion of the limiting reagent. Masses use neutral atomic weights.");
                egui::ScrollArea::horizontal().show(ui, |ui| r.yield_table(ui, values));
            });
        };
        if ui.available_width() > 1070. {
            ui.columns(2, |col| {
                inputs(&mut col[0], &mut self.inputs);
                results(&mut col[1], &self.inputs);
            });
        } else {
            inputs(ui, &mut self.inputs);
            ui.add_space(10.);
            results(ui, &self.inputs);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_integer_and_redox_balances() {
        for (s, n) in [
            ("Fe2O3 + CO -> Fe + CO2", vec![1, 3, 2, 3]),
            (
                "MnO4^- + Fe^2+ + H+ -> Mn^2+ + Fe^3+ + H2O",
                vec![1, 5, 8, 1, 5, 4],
            ),
            ("Fe3+ + e- -> Fe2+", vec![1, 1, 1]),
            ("NH4+ + OH- -> NH3 + H2O", vec![1, 1, 1, 1]),
            ("C2H6+O2=CO2+H2O", vec![2, 7, 4, 6]),
            ("CuSO4.5H2O -> CuSO4 + H2O", vec![1, 1, 5]),
        ] {
            assert_eq!(balance(s.into(), &false.into()).unwrap().coefficients, n);
        }
        for s in ["CO -> H2O", "Fe3+ -> Fe2+", "C + O2 -> CO + CO2"] {
            assert!(balance(s.into(), &false.into()).is_err());
        }
    }
    #[test]
    fn carbon_monoxide_limits_iron() {
        let r = balance("Fe2O3 + CO -> Fe + CO2".into(), &false.into()).unwrap();
        let inputs = ["Fe2O3", "CO"]
            .map(|s| {
                (
                    s.into(),
                    Amount {
                        mol: 1.,
                        grams: false,
                    },
                )
            })
            .into();
        assert_eq!(r.extent(&inputs), 1. / 3.);
    }
}
