use super::super::controls::number;
use super::*;
use egui::{ComboBox, Slider};

impl Lab {
    pub(in super::super) fn train_controls(&mut self, ui: &mut Ui, p: &mut Project) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut p.wave.train.folded.enabled, false, "Straight train");
            ui.selectable_value(&mut p.wave.train.folded.enabled, true, "Folded paths");
        });
        let s = &mut p.wave;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut s.train.model, Propagation::Fresnel, "Fresnel");
            ui.selectable_value(&mut s.train.model, Propagation::Angular, "Angular");
            ui.selectable_value(&mut s.train.model, Propagation::BandLimited, "Band-limited");
        });
        if s.train.folded.enabled {
            self.folded_controls(ui, p);
            return;
        }
        // An inspected cavity encounter can exceed the number of physical parts.
        s.train.station = s.train.station.min(super::super::super::MAX_PARTS);
        let ordered = match order(&p.scene) {
            Ok(v) => v,
            Err(reason) => {
                ui.colored_label(ui.visuals().warn_fg_color, reason);
                return;
            }
        };
        self.train_source(ui, s, &p.scene[ordered[0]]);
        let station = &mut s.train.station;
        *station = (*station).clamp(1, ordered.len() - 1);
        let label = ui.strong("Inspect before and after");
        let name = |i: usize| {
            format!(
                "{} · {} · {:.2} mm",
                i + 1,
                p.scene[i].name(),
                p.scene[i].pos.x
            )
        };
        ComboBox::from_id_salt("wave-station")
            .width(ui.available_width().min(260.))
            .selected_text(name(ordered[*station]))
            .show_ui(ui, |ui| {
                for (n, &i) in ordered.iter().enumerate().skip(1) {
                    ui.selectable_value(station, n, name(i));
                }
            })
            .response
            .labelled_by(label.id);
        let selected = ordered[*station];
        let part = &mut p.scene[selected];
        let mut target = part.pos;
        number(
            ui,
            "Axial position",
            &mut target.x,
            -10000.0..=10000.,
            " mm",
            0.05,
        );
        number(
            ui,
            "Vertical shift",
            &mut target.y,
            -10000.0..=10000.,
            " mm",
            0.001,
        );
        let minimum = part.min_half();
        number(
            ui,
            "Half size",
            &mut part.half,
            minimum..=500.,
            " mm",
            0.005,
        );
        if part.kind == Thin {
            number(ui, "Focal length", &mut part.focal, 5.0..=2000., " mm", 0.1);
            ui.checkbox(&mut part.negative, "Diverging");
        }
        if matches!(part.kind, Polarizer | Rotator | Retarder) {
            ui.add(Slider::new(&mut part.light.axis, -180.0..=180.).text("Axis °"));
        }
        if part.kind == Retarder && part.light.thickness_um == 0. {
            number(
                ui,
                "Retardance",
                &mut part.light.delay,
                0.0..=4000.,
                " nm",
                0.5,
            );
        }
        let moved = part.pos != target;
        ui.separator();
        s.train.screen.controls(ui);
        ui.separator();
        ui.weak("Lenses use their clear radius. Thick or gradient-index glass is a normal-incidence phase screen with coatings and absorption. Internal refraction and multiple returns require geometric tracing.");
        if moved {
            p.move_component(selected, target);
        }
    }

    pub(super) fn train_source(&self, ui: &mut Ui, s: &mut Settings, source: &Part) {
        ui.weak("The bench supplies the distances, apertures, material and plate. Input or Beam sets the incident field.");
        ui.checkbox(&mut s.train.use_polarization, "Use source polarization");
        if s.train.use_polarization {
            ui.weak(format!("Source DoP {:.3}. Detector sums orthogonal modes by intensity. Intermediate planes show the first mode.",source.light.degree));
        }
        if s.input != Input::Complex
            && ui
                .button(format!("Match source width · {:.3} mm", 2. * source.half))
                .clicked()
        {
            s.width_mm = 2. * source.half;
        }
        ui.separator();
    }

    pub(in super::super) fn train_strip(&mut self, ui: &mut Ui, p: &mut Project) {
        if p.wave.train.folded.enabled {
            self.folded_strip(ui, p);
            return;
        }
        let Ok(ordered) = order(&p.scene) else {
            return;
        };
        let station = &mut p.wave.train.station;
        *station = (*station).clamp(1, ordered.len() - 1);
        ui.horizontal_wrapped(|ui| {
            ui.weak("Optical axis");
            for (i, &id) in ordered.iter().enumerate() {
                let part = &p.scene[id];
                if i == 0 {
                    ui.label(part.name());
                } else {
                    ui.weak("›");
                    ui.selectable_value(station, i, part.name())
                        .on_hover_text(format!("Part {} at {:.3} mm", id + 1, part.pos.x));
                }
            }
        });
        let last = ordered.len() - 1;
        let plate = ordered[last];
        let before = p.scene[ordered[last - 1]].pos.x;
        let mut target = p.scene[plate].pos;
        let mut z = target.x - before;
        let end = (10000. - before).clamp(0.001, 1000.);
        if ui
            .add(
                Slider::new(&mut z, 0.001..=end)
                    .logarithmic(true)
                    .clamping(egui::SliderClamping::Edits)
                    .suffix(" mm")
                    .text("Detector gap"),
            )
            .changed()
        {
            target.x = before + z;
            p.move_component(plate, target);
        }
    }
}
