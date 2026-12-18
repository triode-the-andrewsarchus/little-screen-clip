//! The saved mask, painted paths and diagram always use physical mm.
//! Changing the display unit must never round any part of that geometry.
use super::*;

#[derive(Clone, Copy)]
pub(in super::super) struct Units {
    mm_per_unit: f64,
    suffix: &'static str,
}

impl Units {
    pub const MM: Self = Self {
        mm_per_unit: 1.,
        suffix: " mm",
    };

    pub fn picker(ui: &mut Ui, spatial: &mut bool, relay: Relay, nm: f64) -> Self {
        ui.horizontal_wrapped(|ui| {
            ui.label("Coordinates");
            ui.selectable_value(spatial, false, "mm");
            ui.selectable_value(spatial, true, "lp/mm");
        });
        if *spatial {
            let d = relay.lenses[0].focal(nm) * nm * 1e-6;
            let model = if relay.model == Model::Ideal {
                "Scale"
            } else {
                "Nominal scale"
            };
            ui.weak(format!(
                "{model} at {nm:.1} nm · 1 lp/mm = {:.3} µm",
                d * 1000.
            ));
            Self {
                mm_per_unit: d,
                suffix: " lp/mm",
            }
        } else {
            Self::MM
        }
    }

    pub fn length(self, ui: &mut Ui, label: &str, value: &mut f64, zero: bool) {
        let lo = if zero { 0. } else { 1e-7 };
        ui.horizontal(|ui| {
            self.number(ui, label, value, lo, 1e4);
        });
    }

    pub fn coordinate(self, ui: &mut Ui, point: &mut [f64; 2]) {
        ui.horizontal_wrapped(|ui| {
            for (label, value) in ["X", "Y"].into_iter().zip(point) {
                self.number(ui, label, value, -1e5, 1e5);
            }
        });
    }

    fn number(self, ui: &mut Ui, label: &str, value: &mut f64, min: f64, max: f64) {
        let factor = self.mm_per_unit;
        let mut displayed = *value / factor;
        let label = ui.label(label);
        if ui
            .add(
                DragValue::new(&mut displayed)
                    .range(min / factor..=max / factor)
                    .suffix(self.suffix)
                    .speed(0.001 / factor)
                    .max_decimals(7),
            )
            .labelled_by(label.id)
            .changed()
        {
            *value = (displayed * factor).clamp(min, max);
        }
    }
}
