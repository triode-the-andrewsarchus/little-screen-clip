//! Pairwise teaching estimates. The solubility criteria are a screen only.
use super::{
    ELEMENTS, Element,
    maps::{PHYSICAL, en},
};
use egui::Ui;

pub(super) fn show(ui: &mut Ui, z: usize, other: &mut Option<usize>, hovered: Option<usize>) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Compare with");
        egui::ComboBox::from_id_salt("solute")
            .selected_text(other.map_or("Choose element", |b| ELEMENTS[b - 1].name))
            .width(154.)
            .show_ui(ui, |ui| {
                for (i, e) in ELEMENTS.iter().enumerate() {
                    ui.selectable_value(other, Some(i + 1), format!("{} · {}", e.symbol, e.name));
                }
            });
        if other.is_some() && ui.button("Clear").clicked() {
            *other = None;
        }
    });
    ui.weak(if other.is_some() {
        "Shift-click a tile to change the comparison."
    } else {
        "Hover a tile to preview. Shift-click to pin it."
    });
    let Some(b) = other.or(hovered.filter(|&i| i != z)) else {
        return;
    };
    if z == b {
        ui.label("Choose two different elements.");
        return;
    }
    compare_values(ui, &ELEMENTS[z - 1], &ELEMENTS[b - 1]);
    ui.separator();
    let metals = [z, b].into_iter().all(|i| {
        let family = ELEMENTS[i - 1].family;
        family.ends_with(" metal") || matches!(family, "Lanthanide" | "Actinide")
    });
    if let Some((delta, ionic)) = bond(z, b) {
        ui.strong(format!("ΔEN · {delta:.2} Pauling"));
        if !metals {
            ui.add(egui::ProgressBar::new(ionic as f32).text(format!(
                "{:.1}% ionic  ·  {:.1}% covalent",
                100. * ionic,
                100. * (1. - ionic)
            )));
            ui.weak(
                "Empirical estimate for a single bond. Actual bonding depends on the compound.",
            );
        }
    } else {
        ui.weak("Electronegativity unavailable for this pair.");
    }
    if metals {
        alloy(ui, z, b);
    }
}

fn bond(z: usize, b: usize) -> Option<(f64, f64)> {
    let delta = (en(z)? - en(b)?).abs();
    Some((delta, 1. - (-0.25 * delta * delta).exp()))
}

fn compare_values(ui: &mut Ui, a: &Element, b: &Element) {
    egui::Grid::new("pair_properties")
        .striped(true)
        .show(ui, |ui| {
            ui.weak("Property");
            ui.strong(a.symbol);
            ui.strong(b.symbol);
            ui.end_row();
            let mut row = |label: &str, x: &str, y: &str| {
                ui.label(label);
                for v in [x, y] {
                    ui.label(if v.is_empty() { "—" } else { v });
                }
                ui.end_row();
            };
            row("Mass · u", a.mass, b.mass);
            for (i, label) in [
                (0, "Pauling EN"),
                (1, "Radius · pm"),
                (2, "Ionization · eV"),
                (6, "Density · g/cm³"),
            ] {
                row(label, a.properties[i], b.properties[i]);
            }
            let phase = |e: &Element| {
                if e.state.starts_with("Expected") {
                    "Predicted"
                } else {
                    e.state
                }
            };
            row("State", phase(a), phase(b));
        });
}

fn alloy(ui: &mut Ui, z: usize, b: usize) {
    ui.strong("Substitutional alloy · Hume–Rothery");
    let [base, solute] = [&PHYSICAL[z - 1], &PHYSICAL[b - 1]];
    if let (Some(r), Some(s)) = (base.metal, solute.metal) {
        let mismatch = (1. - s / r).abs() * 100.;
        ui.label(format!(
            "Radius ratio {:.3} · {mismatch:.1}% mismatch",
            s / r
        ))
        .on_hover_text(format!("Metallic radii (coordination 12) · {s} / {r} pm"));
        ui.weak(if mismatch < 15. {
            "Below 15% · favorable size match"
        } else {
            "At least 15% · limited substitution likely"
        });
    } else {
        ui.weak("Metallic radii unavailable.");
    }
    if !base.lattice.is_empty() && !solute.lattice.is_empty() {
        let fit = if base.lattice == solute.lattice {
            "same lattice"
        } else {
            "different lattices"
        };
        ui.label(format!("{} / {} · {fit}", base.lattice, solute.lattice));
    } else {
        ui.weak("Lattice data incomplete.");
    }
    let [host, guest] = [&ELEMENTS[z - 1], &ELEMENTS[b - 1]];
    let shared = host.properties[3]
        .split(',')
        .map(str::trim)
        .filter(|s| s.parse::<i32>().is_ok_and(|q| q > 0))
        .filter(|s| guest.properties[3].split(',').any(|t| t.trim() == *s))
        .collect::<Vec<_>>();
    if !shared.is_empty() {
        ui.label(format!("Shared oxidation states  {}", shared.join(", ")));
    } else if host.properties[3].is_empty() || guest.properties[3].is_empty() {
        ui.weak("Valence comparison unavailable.");
    } else {
        ui.label(format!(
            "{}  {}  ·  {}  {}",
            host.symbol, host.properties[3], guest.symbol, guest.properties[3]
        ));
        ui.weak("No shared positive oxidation states listed.");
    }
    ui.weak("Similar valence and low ΔEN favor solubility. Oxidation states only suggest valence. These criteria cannot predict a phase diagram.");
    if let Some(hint) = phase_hint(z, b) {
        ui.separator();
        ui.strong(hint);
    }
}

fn phase_hint(z: usize, b: usize) -> Option<&'static str> {
    match (z.min(b), z.max(b)) {
        (28, 29) | (47, 79) => Some("Continuous solid solution across compositions."),
        (50, 82) => Some("Eutectic · 61.9 wt% Sn at 183 °C"),
        (29, 47) => Some("Eutectic · 71.9 wt% Ag at 779 °C"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pauling_estimate_is_symmetric_and_does_not_invent_unknowns() {
        assert_eq!(bond(11, 17), bond(17, 11));
        assert!((bond(11, 17).unwrap().1 - 0.71).abs() < 0.02);
        assert_eq!(bond(2, 6), None);
        assert_eq!(phase_hint(28, 29), phase_hint(29, 28));
    }
}
