//! Passive component markings, standard values and ideal circuit calculations.
mod bands;
mod plot;
use super::{Ui, card, choice, field, number, row};
use plot::Sweep;
use std::f64::consts::TAU;
const E24: [u16; 24] = [
    10, 11, 12, 13, 15, 16, 18, 20, 22, 24, 27, 30, 33, 36, 39, 43, 47, 51, 56, 62, 68, 75, 82, 91,
];
const E96: [u16; 96] = [
    100, 102, 105, 107, 110, 113, 115, 118, 121, 124, 127, 130, 133, 137, 140, 143, 147, 150, 154,
    158, 162, 165, 169, 174, 178, 182, 187, 191, 196, 200, 205, 210, 215, 221, 226, 232, 237, 243,
    249, 255, 261, 267, 274, 280, 287, 294, 301, 309, 316, 324, 332, 340, 348, 357, 365, 374, 383,
    392, 402, 412, 422, 432, 442, 453, 464, 475, 487, 499, 511, 523, 536, 549, 562, 576, 590, 604,
    619, 634, 649, 665, 681, 698, 715, 732, 750, 768, 787, 806, 825, 845, 866, 887, 909, 931, 953,
    976,
];
fn unit(x: f64, u: &str) -> String {
    let (prefix, factor) = match x.abs() {
        v if v >= 1e9 => ("G", 1e9),
        v if v >= 1e6 => ("M", 1e6),
        v if v >= 1e3 => ("k", 1e3),
        v if v >= 1. || v == 0. => ("", 1.),
        v if v >= 1e-3 => ("m", 1e-3),
        v if v >= 1e-6 => ("µ", 1e-6),
        v if v >= 1e-9 => ("n", 1e-9),
        _ => ("p", 1e-12),
    };
    format!("{} {prefix}{u}", number(x / factor))
}
fn scale(c: char) -> Option<f64> {
    Some(match c {
        'R' | 'r' => 1.,
        'G' => 1e9,
        'M' => 1e6,
        'k' | 'K' => 1e3,
        'm' => 1e-3,
        'u' | 'U' | 'µ' | 'μ' => 1e-6,
        'n' | 'N' => 1e-9,
        'p' | 'P' => 1e-12,
        _ => return None,
    })
}
fn quantity(s: &str, u: &str) -> Option<f64> {
    let body = s.trim().strip_suffix(u).unwrap_or(s.trim()).trim_end();
    let value = if let Ok(x) = body.parse::<f64>() {
        x
    } else {
        let (i, c) = body.char_indices().find(|(_, c)| scale(*c).is_some())?;
        let (left, right) = (&body[..i], &body[i + c.len_utf8()..]);
        if left.is_empty() && right.is_empty() {
            return None;
        }
        let value = if right.is_empty() {
            left.parse().ok()?
        } else {
            if !right.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            format!("{left}.{right}").parse::<f64>().ok()?
        };
        value * scale(c)?
    };
    (value.is_finite() && (1e-18..=1e18).contains(&value)).then_some(value)
}
fn eia96(s: &str) -> Option<f64> {
    if s.len() != 3 || !s.is_ascii() {
        return None;
    }
    let index = s[..2].parse::<usize>().ok()?.checked_sub(1)?;
    let factor = match s.as_bytes()[2] {
        b'Z' => 0.001,
        b'Y' | b'R' => 0.01,
        b'X' | b'S' => 0.1,
        b'A' => 1.,
        b'B' | b'H' => 10.,
        b'C' => 100.,
        b'D' => 1000.,
        b'E' => 10000.,
        b'F' => 100000.,
        _ => return None,
    };
    Some(f64::from(*E96.get(index)?) * factor)
}
fn encoded(s: &str, base: f64) -> Option<f64> {
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (digits, exponent) = s.split_at(s.len().checked_sub(1)?);
    let exponent = exponent.parse::<i32>().ok()?;
    Some(digits.parse::<f64>().ok()? * 10f64.powi(exponent) * base)
}
fn decode(s: &str) -> Vec<(&'static str, String)> {
    let s = s.trim();
    let mut results = Vec::new();
    if !s.is_ascii() && !s.contains(['µ', 'μ', 'Ω']) {
        return results;
    }
    if let Some(x) = eia96(&s.to_ascii_uppercase()) {
        results.push(("Resistor · EIA-96", unit(x, "Ω")));
    }
    let digits = s.bytes().all(|b| b.is_ascii_digit());
    if digits && (3..=4).contains(&s.len()) {
        if let Some(x) = encoded(s, 1.) {
            results.push(("Resistor · SMD", unit(x, "Ω")));
        }
    } else if !(s.len() >= 4 && s.ends_with(['J', 'K', 'M']))
        && !s.contains(['p', 'P', 'n', 'N', 'u', 'U', 'µ', 'μ'])
        && let Some(x) = quantity(s, "Ω")
    {
        results.push(("Resistor", unit(x, "Ω")));
    }
    let (body, tol) = match s.chars().last() {
        Some(c @ ('J' | 'K' | 'M')) if s.len() > 3 => (
            &s[..s.len() - 1],
            match c {
                'J' => " ±5%",
                'K' => " ±10%",
                _ => " ±20%",
            },
        ),
        _ => (s, ""),
    };
    let numeric = body.bytes().all(|b| b.is_ascii_digit());
    for (label, u, base) in [("Capacitor", "F", 1e-12), ("Inductor", "H", 1e-6)] {
        let value = if numeric && body.len() == 3 {
            encoded(body, base)
        } else if numeric && body.len() < 3 {
            body.parse::<f64>().ok().map(|x| x * base)
        } else if body.contains(['R', 'r']) {
            quantity(body, u).map(|x| x * base)
        } else if body.contains(['p', 'P', 'n', 'N', 'u', 'U', 'µ', 'μ', 'm']) || body.ends_with(u)
        {
            quantity(body, u)
        } else {
            None
        };
        if let Some(x) = value
            && x > 0.
        {
            results.push((label, format!("{}{tol}", unit(x, u))));
        }
    }
    results
}
fn bracket(x: f64, stride: usize) -> (f64, f64) {
    let decade = 10f64.powf(x.log10().floor());
    let mut lower = decade;
    for &v in E24.iter().step_by(stride) {
        let y = f64::from(v) * decade / 10.;
        if (x - y).abs() < x * 1e-12 {
            return (y, y);
        }
        if y > x {
            return (lower, y);
        }
        lower = y;
    }
    (lower, decade * 10.)
}

pub(super) struct Electronics {
    tab: usize,
    code: String,
    bands: bands::Bands,
    pair: usize,
    values: [String; 4],
    divider: [String; 4],
    led: [String; 3],
    rc: [String; 4],
}
impl Default for Electronics {
    fn default() -> Self {
        Self {
            tab: 0,
            code: "104".into(),
            bands: Default::default(),
            pair: 0,
            values: ["5", "0.02", "250", "0.1"].map(String::from),
            divider: ["12", "10k", "4k7", ""].map(String::from),
            led: ["5", "2.1", "15m"].map(String::from),
            rc: ["10k", "100n", "1m", "1k"].map(String::from),
        }
    }
}
impl Electronics {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        choice(
            ui,
            &mut self.tab,
            &[
                "Part markings",
                "Ohm’s law",
                "Voltage divider",
                "LED resistor",
                "RC & reactance",
                "Reference",
            ],
        );
        ui.add_space(8.);
        match self.tab {
            0 => self.markings(ui),
            1 => self.ohm(ui),
            2 => circuit(
                ui,
                (
                    "Divider",
                    "Vout = Vin × (R₂ ‖ RL) / (R₁ + (R₂ ‖ RL))",
                    "The optional load is in parallel with the bottom resistor.",
                ),
                &mut self.divider,
                [
                    ("Supply", "V"),
                    ("Top resistor", "Ω"),
                    ("Bottom resistor", "Ω"),
                    ("Load (optional)", "Ω"),
                ],
                |ui, [s, a, b, load]| {
                    let bottom = 1. / (1. / b + 1. / load);
                    let i = s / (a + bottom);
                    row(ui, "Output", unit(i * bottom, "V"));
                    row(ui, "Unloaded", unit(s * b / (a + b), "V"));
                    row(ui, "Supply current", unit(i, "A"));
                    row(ui, "Output resistance", unit(a * b / (a + b), "Ω"));
                    row(ui, "Top dissipation", unit(i * i * a, "W"));
                    row(ui, "Bottom loss", unit((i * bottom).powi(2) / b, "W"));
                    Sweep {
                        title: "Output voltage vs. load resistance",
                        input: "Ω",
                        output: "V",
                        anchor: a * b / (a + b),
                        marked: load,
                    }
                    .show(ui, |r| s / (1. + a / b + a / r));
                },
            ),
            3 => circuit(
                ui,
                (
                    "Series resistor",
                    "R = (Vsupply − Vforward) / I",
                    "For LEDs in series, enter their combined forward drop.",
                ),
                &mut self.led,
                [
                    ("Supply", "V"),
                    ("Forward drop", "V"),
                    ("Target current", "A"),
                ],
                |ui, [s, v, i]| {
                    if s <= v {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            "Supply must exceed the forward drop.",
                        );
                        return;
                    }
                    let r = (s - v) / i;
                    let standard = bracket(r, 1).1;
                    row(ui, "Ideal resistance", unit(r, "Ω"));
                    row(ui, "E24 at or above", unit(standard, "Ω"));
                    row(ui, "E24 current", unit((s - v) / standard, "A"));
                    row(ui, "E24 dissipation", unit((s - v).powi(2) / standard, "W"));
                    Sweep {
                        title: "LED current vs. series resistance",
                        input: "Ω",
                        output: "A",
                        anchor: r,
                        marked: standard,
                    }
                    .show(ui, |resistance| (s - v) / resistance);
                },
            ),
            4 => circuit(
                ui,
                (
                    "First-order RC and reactances",
                    "τ = RC    ·    fc = 1 / (2πRC)",
                    "The RC gains assume an ideal unloaded filter. Inductance affects only reactance and resonance.",
                ),
                &mut self.rc,
                [
                    ("Resistance", "Ω"),
                    ("Capacitance", "F"),
                    ("Inductance", "H"),
                    ("Frequency", "Hz"),
                ],
                |ui, [r, c, l, f]| {
                    let w = TAU * f;
                    row(ui, "RC time constant", unit(r * c, "s"));
                    row(ui, "RC cutoff", unit(1. / (TAU * r * c), "Hz"));
                    row(
                        ui,
                        "Low-pass gain",
                        format!("{:.2} dB", -10. * (1. + (w * r * c).powi(2)).log10()),
                    );
                    row(
                        ui,
                        "High-pass gain",
                        format!("{:.2} dB", -10. * (1. + (1. / (w * r * c)).powi(2)).log10()),
                    );
                    row(ui, "Capacitive |X|", unit(1. / (w * c), "Ω"));
                    row(ui, "Inductive |X|", unit(w * l, "Ω"));
                    row(ui, "LC resonance", unit(1. / (TAU * (l * c).sqrt()), "Hz"));
                    Sweep {
                        title: "Unloaded RC low-pass gain vs. frequency",
                        input: "Hz",
                        output: "dB",
                        anchor: 1. / (TAU * r * c),
                        marked: f,
                    }
                    .show(ui, |freq| {
                        -10. * (1. + (TAU * freq * r * c).powi(2)).log10()
                    });
                },
            ),
            _ => reference(ui),
        }
    }
    fn markings(&mut self, ui: &mut Ui) {
        ui.columns(2, |cols| {
            card(&mut cols[0], "Read a part marking", |ui| {
                field(ui, "Printed code", &mut self.code);
                ui.horizontal_wrapped(|ui| {
                    ui.weak("Examples");
                    for code in ["104K", "4R7", "2n2", "01C", "4701"] {
                        if ui.button(code).clicked() {
                            self.code = code.into();
                        }
                    }
                });
                ui.separator();
                let matches = decode(&self.code);
                if matches.is_empty() {
                    ui.weak("No passive component marking recognized.");
                }
                let code = self.code.trim();
                let code = code.strip_suffix(['J', 'K', 'M']).unwrap_or(code);
                if (3..=4).contains(&code.len()) && code.bytes().all(|n| n.is_ascii_digit()) {
                    let (digits, exponent) = code.split_at(code.len() - 1);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(digits)
                                .size(24.)
                                .monospace()
                                .color(ui.visuals().hyperlink_color),
                        );
                        ui.label("×");
                        ui.label(
                            egui::RichText::new(format!("10^{exponent}"))
                                .size(24.)
                                .monospace(),
                        );
                        ui.weak("Significant digits × multiplier");
                    });
                }
                for (label, value) in matches {
                    row(ui, label, value);
                }
                ui.separator();
                ui.weak(concat!(
                    "Three-digit codes use Ω for resistors, pF for capacitors and ",
                    "µH for inductors. Confirm the component type on its datasheet."
                ));
            });
            card(&mut cols[1], "Resistor bands", |ui| self.bands.show(ui));
        });
    }
    fn ohm(&mut self, ui: &mut Ui) {
        choice(
            ui,
            &mut self.pair,
            &["V + I", "V + R", "I + R", "V + P", "I + P", "R + P"],
        );
        let [a, b] = [[0, 1], [0, 2], [1, 2], [0, 3], [1, 3], [2, 3]][self.pair];
        let labels = ["Voltage", "Current", "Resistance", "Power"];
        let units = ["V", "A", "Ω", "W"];
        let mut inputs = [self.values[a].clone(), self.values[b].clone()];
        circuit(
            ui,
            (
                "Known quantities",
                "V = I × R     ·     P = V × I",
                "Choose any two known quantities above.",
            ),
            &mut inputs,
            [(labels[a], units[a]), (labels[b], units[b])],
            |ui, [x, y]| {
                let (v, i) = match self.pair {
                    0 => (x, y),
                    1 => (x, x / y),
                    2 => (x * y, x),
                    3 => (x, y / x),
                    4 => (y / x, x),
                    _ => ((x * y).sqrt(), (y / x).sqrt()),
                };
                for (idx, value) in [v, i, v / i, v * i].into_iter().enumerate() {
                    if idx != a && idx != b {
                        self.values[idx] = value.to_string();
                    }
                    row(ui, labels[idx], unit(value, units[idx]));
                }
                Sweep {
                    title: "Current vs. resistance at fixed voltage",
                    input: "Ω",
                    output: "A",
                    anchor: v / i,
                    marked: v / i,
                }
                .show(ui, |r| v / r);
            },
        );
        [self.values[a], self.values[b]] = inputs;
    }
}
fn circuit<const N: usize>(
    ui: &mut Ui,
    (title, formula, description): (&str, &str, &str),
    values: &mut [String; N],
    labels: [(&str, &str); N],
    output: impl FnOnce(&mut Ui, [f64; N]),
) {
    ui.columns(2, |cols| {
        card(&mut cols[0], title, |ui| {
            for ((label, u), value) in labels.iter().zip(values.iter_mut()) {
                field(ui, &format!("{label} ({u})"), value);
            }
            ui.weak("SI prefixes work in all fields. Try 4k7, 10m, 0.1µ or 100n.");
            ui.separator();
            ui.monospace(formula);
            ui.weak(description);
        });
        card(&mut cols[1], "Result", |ui| {
            let mut parsed = [0.; N];
            for (i, (label, u)) in labels.iter().enumerate() {
                if label.contains("optional") && values[i].trim().is_empty() {
                    parsed[i] = f64::INFINITY;
                    continue;
                }
                let Some(value) = quantity(&values[i], u) else {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("Enter a positive {label} in {u}."),
                    );
                    return;
                };
                parsed[i] = value;
            }
            output(ui, parsed);
        });
    });
}
fn reference(ui: &mut Ui) {
    ui.columns(2, |cols| {
        card(&mut cols[0], "Preferred values per decade", |ui| {
            for (name, stride) in [("E6", 4), ("E12", 2), ("E24", 1)] {
                ui.strong(name);
                for chunk in E24.chunks(12 * stride) {
                    ui.monospace(
                        chunk
                            .iter()
                            .step_by(stride)
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join("  "),
                    );
                }
            }
            ui.strong("E96  ·  code and value");
            egui::ScrollArea::vertical()
                .max_height((ui.clip_rect().bottom() - ui.cursor().top() - 24.).max(145.))
                .show(ui, |ui| {
                    for (i, chunk) in E96.chunks(4).enumerate() {
                        ui.monospace(
                            chunk
                                .iter()
                                .enumerate()
                                .map(|(j, v)| format!("{:02} → {v}", 4 * i + j + 1))
                                .collect::<Vec<_>>()
                                .join("    "),
                        );
                    }
                });
        });
        card(&mut cols[1], "Passive component codes", |ui| {
            ui.add(
                egui::Label::new(concat!(
                    "Three digits use two significant digits followed by a power of ten. ",
                    "Four-digit resistors use three significant digits."
                ))
                .wrap(),
            );
            ui.monospace("472 = 47 × 10² = 4.7 kΩ, 4.7 nF or 4.7 mH");
            ui.separator();
            ui.strong("EIA-96 multipliers");
            ui.monospace(concat!(
                "Z ×0.001    Y/R ×0.01    X/S ×0.1\n",
                "A ×1        B/H ×10      C ×100\n",
                "D ×1k       E ×10k       F ×100k"
            ));
            ui.separator();
            ui.strong("Tolerance suffixes");
            ui.monospace("J ±5%     K ±10%     M ±20%");
            ui.separator();
            ui.strong("Series and parallel");
            ui.monospace(concat!(
                "Series R or L      a + b\n",
                "Parallel R or L    ab / (a + b)\n",
                "Series C           ab / (a + b)\n",
                "Parallel C         a + b"
            ));
        });
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn common_markings() {
        assert_eq!(decode("104K").last().unwrap().1, "100 mH ±10%");
        assert!(
            decode("104K")
                .iter()
                .any(|(k, s)| *k == "Capacitor" && s == "100 nF ±10%")
        );
        assert_eq!(decode("4R7")[0].1, "4.7 Ω");
        assert_eq!(eia96("01C"), Some(10000.));
        assert_eq!(eia96("96Z"), Some(0.976));
        assert_eq!(decode("4701")[0].1, "4.7 kΩ");
        assert!(decode("ΩµR").is_empty());
    }
    #[test]
    fn si_values() {
        assert_eq!(quantity("4k7", "Ω"), Some(4700.));
        assert_eq!(quantity("15mA", "A"), Some(0.015));
        assert_eq!(quantity("-5", "V"), None);
        assert_eq!(bracket(287., 1), (270., 300.));
        assert_eq!(bracket(330., 1), (330., 330.));
    }
}
