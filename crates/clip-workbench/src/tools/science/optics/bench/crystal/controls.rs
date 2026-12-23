use super::super::{controls::reset_field, polarization::state, value};
use super::*;
use egui::Ui;

impl Part {
    pub fn crystal_controls(&mut self, ui: &mut Ui, nm: f64) -> bool {
        let mut enabled = self.crystal.is_some();
        let title = if self.crystal.is_some_and(|c| c.material.is_biaxial()) {
            "Biaxial crystal"
        } else {
            "Uniaxial crystal"
        };
        if ui.checkbox(&mut enabled, title).changed() {
            self.crystal = enabled.then(Plate::default);
        }
        let Some(p) = self.crystal.as_mut() else {
            return false;
        };
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut p.material, Material::Calcite, "Calcite");
            ui.selectable_value(&mut p.material, Material::Quartz, "Quartz");
            ui.selectable_value(&mut p.material, Material::Ktp, "KTP");
            ui.selectable_value(&mut p.material, Material::Aragonite, "Aragonite");
            ui.selectable_value(&mut p.material, Material::Topaz, "Topaz");
            ui.selectable_value(&mut p.material, Material::Mica, "Mica");
            let custom_uni = matches!(p.material, Material::Constant { .. });
            if ui.selectable_label(custom_uni, "Constant n").clicked()
                && !custom_uni
                && let Some([ordinary, _, extraordinary]) = p.material.principal_indices(nm)
            {
                p.material = Material::Constant {
                    ordinary,
                    extraordinary,
                };
            }
            let custom_bi = matches!(p.material, Material::Biaxial { .. });
            if ui.selectable_label(custom_bi, "Biaxial n").clicked()
                && !custom_bi
                && let Some([nx, ny, nz]) = p.material.principal_indices(nm)
            {
                p.material = Material::Biaxial { nx, ny, nz };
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
        if let Material::Biaxial { nx, ny, nz } = &mut p.material {
            reset_field(ui, "nₓ", nx, 1.530, 1.0..=4., "", 0.0001);
            reset_field(ui, "nᵧ", ny, 1.681, 1.0..=4., "", 0.0001);
            reset_field(ui, "n_z", nz, 1.686, 1.0..=4., "", 0.0001);
        }
        ui.horizontal_wrapped(|ui| {
            ui.weak("Quick axis");
            for (lbl, deg) in [("0°", 0.), ("45°", 45.), ("90°", 90.)] {
                if ui
                    .selectable_label((p.axis_deg - deg).abs() < 0.05, lbl)
                    .clicked()
                {
                    p.axis_deg = deg;
                }
            }
        });
        reset_field(
            ui,
            "Axis from normal",
            &mut p.axis_deg,
            42.,
            -180.0..=180.,
            "°",
            0.25,
        );
        if p.material.is_biaxial() || p.tilt_deg != 0. || p.roll_deg != 0. {
            reset_field(
                ui,
                "Tilt (out-of-plane)",
                &mut p.tilt_deg,
                0.,
                -90.0..=90.,
                "°",
                0.25,
            );
            reset_field(ui, "Roll", &mut p.roll_deg, 0., -180.0..=180., "°", 0.25);
        }
        let crystal = *p;
        if crystal.material.is_biaxial() {
            if let Some([nx, ny, nz]) = crystal.material.principal_indices(nm) {
                value(
                    ui,
                    &format!("Index · {nm:.1} nm"),
                    format!("nₓ {nx:.4} · nᵧ {ny:.4} · n_z {nz:.4}"),
                );
            }
        } else if let Some([no, ne]) = crystal.material.indices(nm) {
            value(
                ui,
                &format!("Index · {nm:.1} nm"),
                format!("nₒ {no:.5} · nₑ {ne:.5}"),
            );
        }
        let axis = self.axis().push(0.);
        if let Some(hit) = Contact::new(self, nm, axis, axis, None)
            && let Some([_, f, e]) = hit.arms(Stokes {
                i: 1.,
                q: 0.,
                u: 0.,
                v: 0.,
            })
        {
            let slopes = |arm: &Arm| {
                let norm_dot = arm.direction.dot(&hit.normal);
                (
                    arm.direction.xy().dot(&self.tangent()) / norm_dot,
                    arm.direction.z / norm_dot,
                )
            };
            let (slope_f, dz_f) = slopes(&f);
            let (slope_e, dz_e) = slopes(&e);
            let readout = if crystal.material.is_biaxial() {
                let (dom_slope, dom_dz) = if slope_f.hypot(dz_f) >= slope_e.hypot(dz_e) {
                    (slope_f, dz_f)
                } else {
                    (slope_e, dz_e)
                };
                if dom_dz.abs() > 1e-4 {
                    format!(
                        "F {:+.2}° · S {:+.2}° · shift {:+.3} mm (z {:+.3} mm)",
                        slope_f.atan().to_degrees(),
                        slope_e.atan().to_degrees(),
                        dom_slope * self.thick,
                        dom_dz * self.thick
                    )
                } else {
                    format!(
                        "F {:+.2}° · S {:+.2}° · shift {:+.3} mm",
                        slope_f.atan().to_degrees(),
                        slope_e.atan().to_degrees(),
                        dom_slope * self.thick
                    )
                }
            } else if dz_e.abs() > 1e-4 {
                format!(
                    "{:+.3}° · shift {:+.4} mm (z {:+.4} mm)",
                    slope_e.atan().to_degrees(),
                    slope_e * self.thick,
                    dz_e * self.thick
                )
            } else {
                format!(
                    "{:+.3}° · shift {:+.4} mm",
                    slope_e.atan().to_degrees(),
                    slope_e * self.thick
                )
            };
            value(ui, "Walk-off (0°)", readout);
        }
        ui.weak("Replaces isotropic glass. Supports thin-film coatings; ray views add separated powers.");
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
        let (m0, m1) = if self.medium.is_biaxial() {
            ("Fast", "Slow")
        } else {
            ("Ordinary", "Extraordinary")
        };
        let label = match self.input {
            None => "Air",
            Some(Eigenwave::Ordinary) => m0,
            Some(Eigenwave::Extraordinary) => m1,
        };
        ui.label(format!(
            "From {label} · tangential k/k₀ {:.5}",
            self.tangent.norm()
        ));
        state(ui, light);
        for (label, a) in ["Air", m0, m1].into_iter().zip(arms) {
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
