//! Passive component markings, standard values and ideal circuit calculations.
mod bands;
mod plot;
use super::super::view;
use super::{Ui, choice, field, number, row};
use plot::{Axis, Graph, Scrub};
mod active;
mod divider;
mod led;
mod markings;
mod network;
mod ohm;
mod power;
mod rc;
mod reference;
mod switching;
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
            left.trim_end().parse().ok()?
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
    if s.len() != 3 || !s.as_bytes()[..2].iter().all(u8::is_ascii_digit) {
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
const TOLERANCES: [(&str, &str); 5] = [
    ("F", "±1%"),
    ("G", "±2%"),
    ("J", "±5%"),
    ("K", "±10%"),
    ("M", "±20%"),
];

fn tolerance(code: &str) -> (&str, &'static str) {
    if code.len() > 3 {
        for (suffix, percent) in TOLERANCES {
            if let Some(body) = code.strip_suffix(suffix)
                && (!matches!(suffix, "F" | "G") || body.bytes().all(|n| n.is_ascii_digit()))
            {
                return (body, percent);
            }
        }
    }
    (code, "")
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
    let (body, tol) = tolerance(s);
    let numeric = body.bytes().all(|b| b.is_ascii_digit());
    let digits = numeric && tol.is_empty();
    if matches!(s, "0" | "00") {
        results.push(("Resistor · jumper", "0 Ω".into()));
    } else if digits && (3..=4).contains(&s.len()) {
        if let Some(x) = encoded(s, 1.) {
            results.push(("Resistor · SMD", unit(x, "Ω")));
        }
    } else if !(numeric && body.len() == 3 && !tol.is_empty())
        && !s.contains(['p', 'P', 'n', 'N', 'u', 'U', 'µ', 'μ'])
        && let Some(x) = quantity(s, "Ω")
    {
        results.push(("Resistor", unit(x, "Ω")));
    }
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
            results.push((label, format!("{} {tol}", unit(x, u)).trim_end().to_owned()));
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

pub(super) const PAGES: &[&str] = &[
    "Part markings",
    "Ohm’s law",
    "Voltage divider",
    "LED resistor",
    "RC & reactance",
    "Filters & amplifiers",
    "PCB & power",
    "555 & converters",
    "Resistor pairs",
    "Reference",
];

pub(super) struct Electronics {
    pub(super) tab: crate::tools::standalone::Page,
    active: active::Designer,
    network: network::Network,
    power: power::Power,
    switching: switching::Switching,
    code: String,
    bands: bands::Bands,
    wedge: usize,
    values: [String; 4],
    divider: [String; 4],
    led: led::Led,
    reference: reference::Reference,
    response: usize,
    rc: [String; 4],
}
impl Default for Electronics {
    fn default() -> Self {
        Self {
            tab: Default::default(),
            active: Default::default(),
            network: Default::default(),
            power: Default::default(),
            switching: Default::default(),
            code: "104".into(),
            bands: Default::default(),
            wedge: 6,
            values: ["5", "0.02", "250", "0.1"].map(String::from),
            divider: ["12", "10k", "4k7", ""].map(String::from),
            led: Default::default(),
            reference: Default::default(),
            response: 0,
            rc: ["10k", "100n", "1m", "1k"].map(String::from),
        }
    }
}
impl Electronics {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        if !self.tab.fixed {
            choice(ui, &mut self.tab.index, PAGES);
            ui.add_space(8.);
        }
        match self.tab.index {
            0 => self.markings(ui),
            1 => self.ohm(ui),
            2 => self.divider(ui),
            3 => self.led.show(ui),
            4 => self.reactance(ui),
            5 => self.active.show(ui),
            6 => self.power.show(ui),
            7 => self.switching.show(ui),
            8 => self.network.show(ui),
            _ => self.reference.show(ui),
        }
    }
}

fn room(ui: &Ui) -> f32 {
    (ui.clip_rect().height() - 56.).clamp(465., 815.)
}
fn input(ui: &mut Ui, label: &str, text: &mut String, u: &str) -> Option<f64> {
    field(ui, &format!("{label} ({u})"), text);
    quantity(text, u)
}
fn reading(ui: &mut Ui, label: &str, value: String) {
    ui.horizontal_wrapped(|ui| {
        ui.strong(label);
        if ui
            .link(egui::RichText::new(&value).size(24.).monospace())
            .on_hover_text("Copy value")
            .clicked()
        {
            ui.ctx().copy_text(value);
        }
    });
}
fn warn(ui: &mut Ui, msg: &str) {
    ui.colored_label(ui.visuals().warn_fg_color, msg);
}
fn bench(ui: &mut Ui, f: impl FnOnce(&mut Ui, &mut Ui, f32)) {
    let h = room(ui);
    let w = (ui.available_width() * 0.34).clamp(328., 425.);
    crate::tools::layout::split(ui, h, w, |left, right| f(left, right, h));
}
fn adjust(
    ui: &mut Ui,
    label: &str,
    x: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    suffix: &str,
) {
    ui.horizontal(|ui| {
        super::field_label(ui, label);
        let speed = (x.abs() / 150.).max(0.001);
        ui.add(
            egui::DragValue::new(x)
                .range(range)
                .speed(speed)
                .max_decimals(5)
                .min_size(egui::vec2(132., 26.))
                .suffix(format!(" {suffix}")),
        );
    });
}
fn preferred(value: f64, series: usize) -> f64 {
    if series == 0 {
        return value;
    }
    let (values, scale): (&[u16], f64) = if series == 1 {
        (&E24, 10.)
    } else {
        (&E96, 100.)
    };
    let decade = 10f64.powf(value.log10().floor());
    values
        .iter()
        .map(|&n| decade * (n as f64 / scale))
        .fold(decade * 10., |a, b| {
            if (a - value).abs() < (b - value).abs() {
                a
            } else {
                b
            }
        })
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
        assert_eq!(decode("104F")[0].1, "100 nF ±1%");
        assert_eq!(decode("4R7")[0].1, "4.7 Ω");
        assert_eq!(decode("4.7M"), decode("4.7MΩ"));
        assert_eq!(decode("4.7K"), decode("4.7k"));
        assert_eq!(decode("1000K"), decode("1000k"));
        assert!(eia96("+1A").is_none());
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
