//! Input interpretation and detection stay separate. A slide uses the
//! projected transmission. An emitter retains its input Stokes map.
use super::*;
use clip_optics::relay::polarized::{Action, Axis};

impl Lab {
    pub(super) fn map_controls(&mut self, ui: &mut Ui, p: &mut Project, map: Option<&LightMap>) {
        let s = &mut p.wave;
        if let Some(map) = map {
            ui.strong(map.source_name());
            let [w, h] = map.size;
            ui.label(format!("{w} × {h} · linear RGB"));
            if let Some(pitch) = map.pitch_mm {
                let span = pitch * f64::from(w.max(h));
                if (0.001..=1000.).contains(&span)
                    && ui
                        .button(format!("Match source span · {span:.4} mm"))
                        .clicked()
                {
                    s.width_mm = span;
                }
            }
            if let Some(sim) = map.simulation {
                let [r, g, b] = sim.wavelengths_nm;
                ui.weak(if sim.rgb {
                    format!("Simulated · {r:.1}, {g:.1}, {b:.1} nm")
                } else {
                    format!("Simulated · {g:.1} nm")
                });
                if sim
                    .wavelengths_nm
                    .iter()
                    .all(|v| (380.0..=780.).contains(v))
                    && ui.button("Match detector wavelengths").clicked()
                {
                    s.rgb = sim.rgb;
                    if sim.rgb {
                        s.wavelengths = sim.wavelengths_nm;
                    } else {
                        p.nm = g;
                    }
                }
            }
        }
        if ui.button("Open capture or Stokes map…").clicked() {
            self.capture_requested = true;
        }
        if s.input == Input::AnalyzerSlide {
            ui.weak("A new coherent field uses the analyzer image as irradiance, including values above one. The original phase and polarization do not transfer.");
            ui.add(
                Slider::new(&mut s.analyzer, -180.0..=180.)
                    .text("Analyzer")
                    .suffix("°"),
            );
        } else {
            ui.weak("Independent source pixels retain their local I, Q, U and V. New optical effects are simulated.");
        }
    }
}

fn axis(ui: &mut Ui, a: &mut Axis) {
    ui.add(
        Slider::new(&mut a.angle_deg, -180.0..=180.)
            .text("Axis")
            .suffix("°"),
    );
    ui.add(
        Slider::new(&mut a.ellipticity_deg, -45.0..=45.)
            .text("Ellipticity")
            .suffix("°"),
    );
    ui.horizontal_wrapped(|ui| {
        for (label, angle, ellipticity) in [
            ("S", 0., 0.),
            ("P", 90., 0.),
            ("45°", 45., 0.),
            ("+V", 0., 45.),
            ("−V", 0., -45.),
        ] {
            if ui.small_button(label).clicked() {
                *a = Axis {
                    angle_deg: angle,
                    ellipticity_deg: ellipticity,
                };
            }
        }
    });
}

pub(super) fn illumination(ui: &mut Ui, s: &mut Settings) {
    ui.separator();
    ui.checkbox(&mut s.polarized.jones, "Coherent Jones relay")
        .on_hover_text("Carry both transverse electric field components through both lenses and the mask. Requires one coherent direction.");
    if !s.jones_relay() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label("Phase of");
        ui.selectable_value(&mut s.p_component, false, "S");
        ui.selectable_value(&mut s.p_component, true, "P");
    });
    if s.input == Input::Complex {
        ui.weak("Both input components propagate. Texture peaks and adaptive masks use the selected component as reference.");
    } else {
        ui.label("Incident polarization");
        ui.push_id("launch-axis", |ui| axis(ui, &mut s.polarized.launch));
    }
    if (s.coherence() < 1. || s.illumination.extended())
        && ui.button("Use one coherent direction").clicked()
    {
        s.coherent = 1.;
        s.illumination.profile = clip_optics::illumination::Profile::Point;
    }
}

pub(super) fn controls(ui: &mut Ui, s: &mut Settings) {
    if s.input.independent()
        && s.relay.model != Model::Ideal
        && ui
            .button("Set ideal 4f relay for independent emitters")
            .clicked()
    {
        s.relay.model = Model::Ideal;
    }
    let setup = &mut s.polarized;
    ui.separator();
    let p = &mut setup.pupil;
    let name = |v| match v {
        Action::Both => "Same mask on both axes",
        Action::Reference => "Clear reference axis",
        Action::Polarizer => "Block second axis",
        Action::Retarder => "Phase on first axis only",
        Action::Complement => "Complementary intensities",
    };
    let label = ui.strong("Fourier-plane polarization");
    ComboBox::from_id_salt("polar-mask")
        .selected_text(name(p.action))
        .width(ui.available_width().min(252.))
        .show_ui(ui, |ui| {
            for v in [
                Action::Both,
                Action::Polarizer,
                Action::Reference,
                Action::Retarder,
                Action::Complement,
            ] {
                ui.selectable_value(&mut p.action, v, name(v));
            }
        })
        .response
        .labelled_by(label.id);
    if p.action != Action::Polarizer {
        number(ui, "Axis 2 delay", &mut p.delay_nm, -1e6..=1e6, " nm", 0.5);
    }
    if p.action != Action::Both || p.delay_nm != 0. {
        ui.weak("The drawing sets the first axis. Its orthogonal partner follows the rule above.");
        ui.push_id("pupil-axis", |ui| axis(ui, &mut p.axis));
    }
    ui.checkbox(&mut setup.analyze, "Viewing analyzer");
    if setup.analyze {
        ui.push_id("view-axis", |ui| axis(ui, &mut setup.detector));
        ui.weak("Output and difference include the analyzer. Fields and Stokes maps stay before it. Ideal PSF and MTF use unpolarized light.");
    }
}
