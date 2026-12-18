use super::super::{controls::reset_field, polarization::state};
use super::*;
use egui::Ui;

impl Part {
    pub fn crystal_controls(&mut self, ui: &mut Ui, nm: f64) -> bool {
        let mut enabled = self.crystal.is_some();
        if ui.checkbox(&mut enabled, "Uniaxial crystal").changed() {
            self.crystal = enabled.then(Plate::default);
        }
        let Some(p) = self.crystal.as_mut() else {
            return false;
        };
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut p.material, Material::Calcite, "Calcite");
            ui.selectable_value(&mut p.material, Material::Quartz, "Quartz");
            let custom = matches!(p.material, Material::Constant { .. });
            if ui.selectable_label(custom, "Constant n").clicked()
                && !custom
                && let Some([ordinary, extraordinary]) = p.material.indices(nm)
            {
                p.material = Material::Constant {
                    ordinary,
                    extraordinary,
                };
            }
        });
        if let Material::Constant {
            ordinary,
            extraordinary,
        } = &mut p.material
        {
            reset_field(ui, "Ordinary n", ordinary, 1.658, 1.0..=4., "", 0.0001);
            reset_field(
                ui,
                "Extraordinary n",
                extraordinary,
                1.486,
                1.0..=4.,
                "",
                0.0001,
            );
        }
        reset_field(
            ui,
            "Axis from normal",
            &mut p.axis_deg,
            42.,
            -180.0..=180.,
            "°",
            0.25,
        );
        let crystal = *p;
        if let Some([no, ne]) = crystal.material.indices(nm) {
            ui.monospace(format!("{nm:.1} nm · n_o {no:.5} · n_e {ne:.5}"));
        }
        if let Some(hit) = Contact::new(self, nm, self.axis().push(0.), None)
            && let Some([_, _, e]) = hit.arms(Stokes {
                i: 1.,
                q: 0.,
                u: 0.,
                v: 0.,
            })
        {
            let slope = e.direction.xy().dot(&self.tangent()) / e.direction.dot(&hit.normal);
            ui.label(format!(
                "At normal incidence · walk-off {:+.3}° · shift {:+.4} mm",
                slope.atan().to_degrees(),
                slope * self.thick
            ));
        }
        ui.weak("Clear uncoated faces in air. Axis in the bench section. Ray views add separated powers. Use the wave train for overlapping modes and internal interference.");
        true
    }
}

impl Contact {
    pub fn inspect(self, ui: &mut Ui, light: Stokes) {
        let Some(arms) = self.arms(light) else {
            return;
        };
        ui.separator();
        ui.strong("Crystal interface");
        let label = match self.input {
            None => "Air",
            Some(Eigenwave::Ordinary) => "Ordinary",
            Some(Eigenwave::Extraordinary) => "Extraordinary",
        };
        ui.label(format!(
            "From {label} · tangential k/k₀ {:.5}",
            self.tangent.norm()
        ));
        state(ui, light);
        for (label, a) in ["Air", "Ordinary", "Extraordinary"].into_iter().zip(arms) {
            let action = if a.mode.is_some() == self.input.is_some() {
                "reflected"
            } else {
                "transmitted"
            };
            ui.strong(format!("{label} · {action}"));
            let obliquity = a
                .direction
                .dot(&self.normal)
                .abs()
                .min(1.)
                .acos()
                .to_degrees();
            let walkoff = a.wave_normal.angle(&a.direction).to_degrees();
            ui.label(format!("Ray {obliquity:.3}° · walk-off {walkoff:.3}°"));
            if a.stokes[0] > 1e-12 {
                state(ui, stokes(a.stokes));
            } else {
                ui.weak("Extinguished");
            }
        }
    }
}
