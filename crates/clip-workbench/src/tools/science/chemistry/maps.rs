//! One numeric scale per property, shared by all four layouts.
use super::{ELEMENTS, LazyLock, phase, value, view};
use egui::{Color32, Rect, Sense, Ui, vec2};

pub(super) struct Physical {
    extra: [Option<f64>; 3],
    pub lattice: &'static str,
    pub metal: Option<f64>,
    pub filling: &'static str,
}
pub(super) static PHYSICAL: LazyLock<Vec<Physical>> = LazyLock::new(|| {
    include_str!("data/physical.tsv")
        .lines()
        .map(|row| {
            let mut f = row.split('\t').skip(1);
            Physical {
                extra: std::array::from_fn(|_| f.next().unwrap().parse().ok()),
                lattice: f.next().unwrap(),
                metal: f.next().unwrap().parse().ok(),
                filling: f.next().unwrap(),
            }
        })
        .collect()
});
#[derive(Clone, Copy, PartialEq)]
enum MapKind {
    Families,
    State,
    Mass,
    PubChem(usize),
    Extra(usize),
    Difference,
}
use MapKind::*;
const MAPS: [(MapKind, &str, &str); 13] = [
    (Families, "Family", ""),
    (State, "Phase", ""),
    (Mass, "Atomic mass", "u"),
    (PubChem(0), "Electronegativity", ""),
    (Difference, "ΔEN from selection", ""),
    (PubChem(1), "Atomic radius", "pm"),
    (PubChem(2), "First ionization", "eV"),
    (PubChem(6), "Density", "g/cm³"),
    (PubChem(4), "Melting point", "K"),
    (PubChem(5), "Boiling point", "K"),
    (Extra(0), "Crustal abundance", "ppm"),
    (Extra(1), "Thermal conductivity", "W/(m·K)"),
    (Extra(2), "Electrical conductivity", "S/m"),
];
const STATES: [(&str, [u8; 3]); 5] = [
    ("Solid", [143, 173, 205]),
    ("Liquid", [75, 211, 192]),
    ("Gas", [238, 208, 92]),
    ("Supercritical", [241, 133, 181]),
    ("Unknown", [155, 155, 155]),
];
fn state_color(state: &str) -> Color32 {
    let [r, g, b] = STATES
        .iter()
        .find(|(name, _)| *name == state)
        .unwrap_or(&STATES[4])
        .1;
    Color32::from_rgb(r, g, b)
}

pub(super) fn en(z: usize) -> Option<f64> {
    ELEMENTS[z - 1].properties[0].parse().ok()
}

impl MapKind {
    fn measure(self, z: usize, base: usize) -> Option<f64> {
        let e = &ELEMENTS[z - 1];
        match self {
            Families | State => None,
            Mass => Some(e.weight()),
            Difference => Some((en(z)? - en(base)?).abs()),
            PubChem(4 | 5) if matches!(e.symbol, "C" | "As") => None,
            PubChem(4) if e.symbol == "He" => None,
            PubChem(i) => e.properties[i].parse().ok(),
            Extra(i) => PHYSICAL[z - 1].extra[i],
        }
    }
    fn scale(self, n: f64) -> f64 {
        if matches!(self, Extra(_) | PubChem(6)) {
            n.max(1e-30).log10()
        } else {
            n
        }
    }
}
fn fmt(n: f64, unit: &str) -> String {
    if n != 0. && !(0.001..100000.).contains(&n) {
        format!("{n:.3e} {unit}")
    } else {
        format!("{} {unit}", (n * 10000.).round() / 10000.)
    }
}
pub(super) fn more(ui: &mut Ui, z: usize) {
    for &(kind, name, unit) in &MAPS[10..] {
        if let Some(n) = kind.measure(z, z) {
            value(ui, name, fmt(n, unit));
        }
    }
}
pub(super) struct Scheme {
    index: usize,
    pub temperature: f32,
    pub pressure: f32,
}
impl Default for Scheme {
    fn default() -> Self {
        Self {
            index: 0,
            temperature: 298.15,
            pressure: 101.325,
        }
    }
}
fn gradient(x: f32) -> Color32 {
    let low = Color32::from_rgb(112, 153, 235);
    let mid = Color32::from_rgb(94, 219, 185);
    let high = Color32::from_rgb(255, 164, 77);
    if x < 0.5 {
        low.lerp_to_gamma(mid, x * 2.)
    } else {
        mid.lerp_to_gamma(high, 2. * x - 1.)
    }
}
impl Scheme {
    pub fn fields(&mut self, ui: &mut Ui) {
        ui.label("Color by");
        egui::ComboBox::from_id_salt("element_palette")
            .selected_text(MAPS[self.index].1)
            .width(176.)
            .show_ui(ui, |ui| {
                for (i, (_, label, _)) in MAPS.iter().enumerate() {
                    ui.selectable_value(&mut self.index, i, *label);
                }
            });
    }
    pub fn families(&self) -> bool {
        self.index == 0
    }
    pub fn state(&self) -> bool {
        self.index == 1
    }
    pub fn atmosphere(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().slider_width = (ui.available_width() * 0.28).clamp(88., 260.);
            ui.label("Temperature");
            view::value_slider(
                ui,
                "7000.00 K",
                egui::Slider::new(&mut self.temperature, 1.0..=7000.)
                    .logarithmic(true)
                    .suffix(" K")
                    .max_decimals(2),
            );
            ui.label("Pressure");
            view::value_slider(
                ui,
                "20000.000 kPa",
                egui::Slider::new(&mut self.pressure, 0.1..=20000.)
                    .logarithmic(true)
                    .suffix(" kPa")
                    .max_decimals(3),
            );
            if ui.button("25 °C · 1 atm").clicked() {
                self.temperature = 298.15;
                self.pressure = 101.325;
            }
        });
    }
    pub fn readout(&self, z: usize, base: usize) -> String {
        let (kind, name, unit) = MAPS[self.index];
        match kind {
            Families => ELEMENTS[z - 1].family.into(),
            State => phase::classify(&ELEMENTS[z - 1], self.temperature, self.pressure).into(),
            _ => format!(
                "{name} · {}",
                kind.measure(z, base)
                    .map_or_else(|| "Unavailable".into(), |n| fmt(n, unit))
            ),
        }
    }
    pub fn colors(&self, base: usize) -> [Color32; 118] {
        let kind = MAPS[self.index].0;
        let (lo, hi) = bounds(kind, base);
        std::array::from_fn(|i| match kind {
            Families => ELEMENTS[i].color(),
            State => state_color(phase::classify(
                &ELEMENTS[i],
                self.temperature,
                self.pressure,
            )),
            _ => kind
                .measure(i + 1, base)
                .map_or(Color32::from_gray(148), |v| {
                    gradient(
                        ((kind.scale(v) - kind.scale(lo))
                            / (kind.scale(hi) - kind.scale(lo)).max(1e-12))
                            as f32,
                    )
                }),
        })
    }
    pub fn legend(&self, ui: &mut Ui, base: usize) {
        let (kind, _, unit) = MAPS[self.index];
        ui.horizontal_wrapped(|ui| {
            if self.state() {
                for (name, _) in STATES {
                    let (r, _) = ui.allocate_exact_size(vec2(12., 12.), Sense::hover());
                    ui.painter().rect_filled(r, 3., state_color(name));
                    ui.label(name);
                }
                ui.weak("Outside the model or missing data → Unknown");
            } else if kind == Difference && en(base).is_none() {
                ui.weak("Choose an element with a known electronegativity.");
            } else {
                let (lo, hi) = bounds(kind, base);
                ui.label(fmt(lo, unit));
                let (r, _) = ui.allocate_exact_size(vec2(160., 14.), Sense::hover());
                for i in 0..80 {
                    let x = r.left() + i as f32 * 2.;
                    ui.painter().rect_filled(
                        Rect::from_min_size(egui::pos2(x, r.top()), vec2(2., 14.)),
                        0.,
                        gradient(i as f32 / 79.),
                    );
                }
                ui.label(fmt(hi, unit));
                if matches!(kind, Extra(_) | PubChem(6)) {
                    ui.weak("Log scale");
                }
                ui.weak("Gray · no data");
                ui.separator();
                ui.strong(format!(
                    "{} · {}",
                    ELEMENTS[base - 1].symbol,
                    self.readout(base, base)
                ));
            }
        });
    }
}
fn bounds(kind: MapKind, base: usize) -> (f64, f64) {
    (1..=118)
        .filter_map(|z| kind.measure(z, base))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), n| {
            (l.min(n), h.max(n))
        })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn color_scale_follows_selected_atom_and_preserves_unknowns() {
        assert_eq!(Difference.measure(6, 6), Some(0.));
        assert_eq!(Difference.measure(6, 2), None);
        assert!(Extra(2).measure(29, 6).unwrap() > 55e6);
        for &(map, _, _) in &MAPS[2..] {
            let (a, b) = bounds(map, 6);
            assert!(a < b);
        }
    }
}
