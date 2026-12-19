//! Input interpretation and detection stay separate. A slide uses the
//! projected transmission. An emitter retains its input Stokes map.
use super::*;
use clip_optics::relay::polarized::{Action, Axis, Orientation, PolarMask};

impl Lab {
    pub(super) fn map_controls(&mut self, ui: &mut Ui, p: &mut Project, map: Option<&LightMap>) {
        let s = &mut p.wave;
        if self.camera_plate.is_some() {
            ui.label("Hybrid plate · before analyzer");
            if ui.button("Use bench source").clicked() {
                self.camera_plate = None;
                ui.ctx().request_repaint();
                return;
            }
        }
        if let Some(map) = map {
            ui.strong(map.source_name());
            let [w, h] = map.size;
            ui.label(format!("{w} × {h} · linear RGB"));
            if let Some(span) = map.span_mm()
                && ui
                    .button(format!("Match source span · {span:.4} mm"))
                    .clicked()
            {
                s.width_mm = span;
            } else if map.pitch_mm.is_some() && map.span_mm().is_none() {
                ui.weak("The source span exceeds the relay range. Set the long edge manually.");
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
            self.camera_plate = None;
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
    ui.checkbox(&mut s.polarized.jones, "Polarized Jones relay")
        .on_hover_text("Propagate both field components through both lenses. Sum the Stokes vectors of independent directions and polarizations.");
    if !s.jones_relay() {
        return;
    }
    if !s.averaged() || s.input == Input::Complex {
        ui.horizontal_wrapped(|ui| {
            ui.label(if s.averaged() {
                "Texture from"
            } else {
                "Phase of"
            });
            ui.selectable_value(&mut s.p_component, false, "S");
            ui.selectable_value(&mut s.p_component, true, "P");
        });
    }
    if s.input == Input::Complex {
        ui.weak("Both input components propagate. Texture peaks and adaptive masks use the selected component as reference.");
    } else {
        ui.label("Incident polarization");
        ui.add(Slider::new(&mut s.polarized.degree,0.0..=1.).text("Degree"))
            .on_hover_text("0 is unpolarized. 1 is fully polarized. Independent orthogonal modes carry (1 ± degree)/2 of each direction’s power.");
        ui.push_id("launch-axis", |ui| axis(ui, &mut s.polarized.launch));
    }
    if s.averaged() {
        ui.weak("The detector averages Stokes vectors. Choose a fixed mask to compare independent modes.");
        if ui.button("Use a single Jones field").clicked() {
            s.coherent = 1.;
            s.polarized.degree = 1.;
            s.illumination.profile = clip_optics::illumination::Profile::Point;
        }
    }
}

pub(super) fn controls(ui: &mut Ui, s: &mut Settings, nm: f64) {
    let nm = s.reference_nm(nm);
    if s.input.independent()
        && s.relay.model != Model::Ideal
        && ui.button("Use exact ideal 4f convolution").clicked()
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
        delay(ui, p, nm);
    }
    if p.action != Action::Both || p.delay_nm != 0. || p.pattern.varies() {
        ui.weak("The drawing sets the first axis. Its orthogonal partner follows the rule above. Edit the local orientation in Mask.");
        ui.push_id("pupil-axis", |ui| axis(ui, &mut p.axis));
    }
    ui.checkbox(&mut setup.analyze, "Viewing analyzer");
    if setup.analyze {
        ui.push_id("view-axis", |ui| axis(ui, &mut setup.detector));
        ui.weak("Output and difference include the analyzer. Fields and Stokes maps stay before it. Ideal PSF and MTF use unpolarized light.");
    }
}

fn delay(ui: &mut Ui, p: &mut PolarMask, nm: f64) {
    number(ui, "Axis 2 delay", &mut p.delay_nm, -1e6..=1e6, " nm", 0.5);
    ui.horizontal_wrapped(|ui| {
        ui.weak(format!("At {nm:.0} nm"));
        for (label, m) in [("Zero", 0.), ("λ/4", 0.25), ("λ/2", 0.5)] {
            if ui.small_button(label).clicked() {
                p.delay_nm = nm * m;
            }
        }
    });
}

fn geometry(ui: &mut Ui, p: &mut PolarMask, nm: f64) {
    let t = &mut p.pattern;
    match t.orientation {
        Orientation::Azimuth => {
            ui.horizontal_wrapped(|ui| {
                ui.label("Order 2q");
                ui.add(DragValue::new(&mut t.order).range(-32..=32));
                if ui
                    .small_button("Radial")
                    .on_hover_text("Pass radial polarization and block the tangential axis")
                    .clicked()
                {
                    p.axis = Axis::default();
                    p.action = Action::Polarizer;
                    t.order = 2;
                }
                if ui
                    .small_button("q-plate")
                    .on_hover_text("Half-wave delay with q = ½")
                    .clicked()
                {
                    p.axis = Axis::default();
                    p.action = Action::Both;
                    p.delay_nm = nm * 0.5;
                    t.order = 1;
                }
            });
        }
        Orientation::Grating => {
            number(ui, "Period", &mut t.period_mm, 1e-6..=1e5, " mm", 0.001);
            ui.add(
                Slider::new(&mut t.direction_deg, -180.0..=180.)
                    .text("Direction")
                    .suffix("°"),
            );
        }
        _ => return,
    }
    ui.horizontal_wrapped(|ui| {
        for (label, v) in ["x", "y"].into_iter().zip(&mut t.center_mm) {
            ui.label(label);
            ui.add(
                DragValue::new(v)
                    .range(-1e5..=1e5)
                    .suffix(" mm")
                    .speed(0.001),
            );
        }
        if ui.small_button("Recenter").clicked() {
            t.center_mm = [0.; 2];
        }
    });
}

impl Lab {
    pub(in super::super) fn paint_axes(&mut self) {
        self.editor.pen.ink = clip_optics::mask::paint::Ink::Phase;
        self.editor.pen.phase_deg = 90.;
        self.editor.pen.conjugate = false;
        self.editor.tool = editor::Tool::Draw;
    }

    pub(super) fn pupil_pattern(&mut self, ui: &mut Ui, s: &mut Settings, nm: f64) {
        let p = &mut s.polarized.pupil;
        let previous = p.pattern.orientation;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Pupil axes");
            for (value, name) in [
                (Orientation::Uniform, "Fixed"),
                (Orientation::Azimuth, "Vortex"),
                (Orientation::Grating, "Grating"),
                (Orientation::Drawing, "Painted"),
            ] {
                ui.selectable_value(&mut p.pattern.orientation, value, name);
            }
        });
        let orientation = p.pattern.orientation;
        if orientation == Orientation::Uniform {
            return;
        }
        if previous != orientation {
            if p.action == Action::Both && p.delay_nm == 0. {
                p.delay_nm = nm * 0.5;
            }
            if orientation == Orientation::Drawing {
                self.paint_axes();
            }
        }
        geometry(ui, p, nm);
        if orientation == Orientation::Drawing && ui.small_button("Use 90° phase brush").clicked()
        {
            self.paint_axes();
        }
        if p.action != Action::Polarizer {
            delay(ui, p, nm);
        }
        if p.action == Action::Both && p.delay_nm == 0. {
            ui.weak("Equal phase on both axes hides the pattern. Try λ/2.");
        }
        if p.axis.ellipticity_deg.abs() == 45. {
            ui.weak(
                "Circular eigenstates have no preferred direction. Change ellipticity in Input.",
            );
        }
        ui.weak(canvas::axes::hint(s));
        ui.separator();
    }
}

pub(super) fn local_axis(ui: &mut Ui, [i, q, u, v]: [f64; 4]) {
    ui.strong("First eigenpolarization");
    if i == 0. {
        ui.weak("Opaque · neither polarization is transmitted.");
    } else if q.hypot(u).hypot(v) < 0.99999 {
        ui.weak("Unresolved axis · averaged Jones matrix at the defect.");
    } else {
        show_state(ui, [i, q, u, v]);
    }
}

pub(super) fn beam_state(ui: &mut Ui, r: &ResultSet, plane: Plane, i: usize) {
    if r.emitter.is_some()
        && !matches!(
            plane,
            Plane::Object | Plane::Output | Plane::Spectrum | Plane::Filtered
        )
    {
        return;
    }
    if (r.emitter.is_some() || r.jones_relay) && plane == Plane::Output {
        ui.weak("Simulated Stokes before viewing analyzer");
    }
    show_state(ui, r.observed(plane, i));
}
fn show_state(ui: &mut Ui, [i, q, u, v]: [f64; 4]) {
    use super::super::super::{light::Stokes, polarization};
    let light = Stokes { i, q, u, v };
    polarization::state(ui, light);
    polarization::graphics(ui, light, None);
}
