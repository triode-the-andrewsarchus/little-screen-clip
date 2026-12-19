use super::*;
use clip_optics::field::Propagation;
use std::time::Duration;

impl Lab {
    pub(super) fn experiment_controls(&mut self, ui: &mut Ui, p: &mut Project) {
        let nm = p.wave.reference_nm(p.nm);
        let e = &mut p.wave.experiment;
        let before = e.kind;
        let picker_label = ui.label("Choose an experiment");
        ComboBox::from_id_salt("experiments")
            .width(ui.available_width().min(260.))
            .selected_text(e.kind.name())
            .show_ui(ui, |ui| {
                for (kind, label) in Demo::ALL {
                    ui.selectable_value(&mut e.kind, kind, label);
                }
            })
            .response
            .labelled_by(picker_label.id);
        if before != e.kind || ui.small_button("Reset experiment").clicked() {
            *e = Experiment::preset(e.kind);
            self.animate = false;
            p.wave.object_beam = e.kind == Demo::Hologram;
            p.wave.p_component = false;
            self.display.focus = View::Output;
            self.display.sample = None;
        }
        ui.weak(lesson(e.kind));
        if e.kind.interferometer() {
            arms(ui, e, nm);
        } else {
            screen(ui, e, nm);
        }
        ui.separator();
        analyzer(ui, e);
        ui.horizontal_wrapped(|ui| {
            ui.label("Phase of");
            ui.selectable_value(&mut p.wave.p_component, false, "S");
            ui.selectable_value(&mut p.wave.p_component, true, "P");
        });
        ui.weak("Click a field and choose Inspect for a cross section, local polarization and complex export.");
    }

    pub(super) fn beam(&mut self, ui: &mut Ui, s: &mut Settings) {
        ui.strong("Coherent illumination");
        ui.checkbox(&mut s.object_beam, "Use input as illumination");
        beam_description(ui, s);
        let e = &mut s.experiment;
        if !s.object_beam || s.input != Input::Complex {
            ui.add(Slider::new(&mut e.axis_deg, -90.0..=90.).text("Azimuth °"));
            ui.add(Slider::new(&mut e.ellipticity_deg, -45.0..=45.).text("Ellipticity °"));
        } else {
            ui.weak("Both Jones components of the imported field set the illumination.");
        }
        ui.separator();
        if e.kind.interferometer() && s.mode == Mode::Experiment {
            ui.strong("Mutual coherence");
            ui.add(Slider::new(&mut e.overlap, 0.0..=1.).text("Spatial overlap"));
            number(
                ui,
                "Coherence length",
                &mut e.coherence_um,
                0.0..=1e8,
                " µm",
                0.05,
            );
            ui.weak("Gaussian envelope with the specified RMS length. Zero gives infinite temporal coherence.");
            if e.kind == Demo::Etalon {
                ui.weak("Overlap sets the common fraction of all passes. The rest add in intensity. Coherence drops with each additional round trip.");
            } else {
                ui.weak("Arm fields remain available separately.");
            }
        }
        if !s.object_beam || s.input != Input::Complex {
            wavelengths(ui, s);
        }
        if s.mode == Mode::Train {
            ui.checkbox(&mut s.p_component, "Show P phase");
        }
        ui.strong("Reading polarization");
        ui.weak("Linear hue follows twice the azimuth. Saturation measures linear fraction. Orange and blue indicate positive and negative circular polarization. Brightness follows intensity.");
    }

    pub(in super::super) fn experiment_strip(&mut self, ui: &mut Ui, s: &mut Settings, nm: f64) {
        let lambda = s.reference_nm(nm) * 0.001;
        let e = &mut s.experiment;
        let arms = e.kind.interferometer();
        let far = e.model == Propagation::FarField && !arms;
        ui.horizontal_wrapped(|ui| {
            ui.strong(e.kind.name());
            if !far {
                ui.toggle_value(&mut self.animate, "Scan");
                if self.animate && !self.job.paused {
                    if !self.job.busy && self.job.error.is_none() {
                        let span = if arms { lambda * 0.04 } else { 0.6 };
                        if arms {
                            e.delay_um = (e.delay_um + span).min(1e6);
                        } else {
                            e.distance_mm = (e.distance_mm + span).rem_euclid(200.);
                        }
                    }
                    ui.ctx().request_repaint_after(Duration::from_millis(40));
                }
            }
            if arms {
                let text = match e.kind {
                    Demo::Michelson => "Mirror Δz",
                    Demo::Rings => "Gap",
                    Demo::Etalon => "Gap",
                    _ => "OPD",
                };
                let lo = if e.kind == Demo::Etalon { 0.01 } else { -5. };
                ui.add(
                    Slider::new(&mut e.delay_um, lo..=20.)
                        .text(text)
                        .suffix(" µm")
                        .clamping(egui::SliderClamping::Edits)
                        .max_decimals(5),
                );
            } else {
                let (lo, hi) = if far { (1., 6000.) } else { (0., 200.) };
                ui.add(
                    Slider::new(&mut e.distance_mm, lo..=hi)
                        .text("Detector")
                        .suffix(" mm")
                        .clamping(egui::SliderClamping::Edits),
                );
            }
        });
    }
}

fn lesson(kind: Demo) -> &'static str {
    use Demo::*;
    match kind {
        Young => {
            "Separate the slits to compress the fringes. A finite slit envelope modulates the interference pattern."
        }
        Slit => {
            "Narrow the slit and watch the central maximum expand. The first zero occurs at λz divided by the width."
        }
        Airy => {
            "A circular stop forms concentric rings. Compare the first dark radius with the Airy prediction."
        }
        Poisson => {
            "Fresnel waves around an opaque disk meet on axis. Scrub the detector through the shadow."
        }
        Grating => {
            "Each period contributes the same phase step. The first order is displaced by λz divided by the period."
        }
        ZonePlate => {
            "Alternating transparent half-wave zones focus at the design wavelength. Scan through the nominal focus."
        }
        Blades => "Opposite straight edges give overlapping spikes. Try odd and even blade counts.",
        Speckle => {
            "Each physical screen cell adds a reproducible random phase. Change the illuminated radius to resize the grains."
        }
        Michelson => {
            "A reflected arm makes a round trip. Moving one mirror by half a wavelength shifts a fringe by one period."
        }
        MachZehnder => {
            "Two reciprocal splitters mix two arms. Compare the complementary ports while changing path length."
        }
        Polarization => {
            "Orthogonal arms carry which-path information. Insert a 45° analyzer to recover fringes."
        }
        Rings => {
            "Reflections above and below a spherical air film have opposite signs. At contact the center is dark."
        }
        Etalon => {
            "A lossless air wedge sums infinitely many round trips. Each point acts as parallel mirrors, neglecting lateral walk-off. Increase reflectivity to narrow the resonances."
        }
        Stress => {
            "This synthetic retarder has radial axes and quadratic retardance. Cross the analyzer to reveal an isochromatic pattern."
        }
        Modulator => {
            "Shape the field with amplitude and phase expressions, then move the detector or inspect the spatial spectrum."
        }
        Hologram => {
            "Record a linear amplitude plate using an off-axis reference. Its conjugate illuminates the plate to form a real image. The zero order and twin remain visible."
        }
    }
}

fn analyzer(ui: &mut Ui, e: &mut Experiment) {
    let mut on = e.analyzer.is_some();
    if ui.checkbox(&mut on, "Detector analyzer").changed() {
        e.analyzer = on.then_some(45.);
    }
    if let Some(axis) = &mut e.analyzer {
        ui.add(Slider::new(axis, -90.0..=90.).text("Axis °"));
        ui.horizontal(|ui| {
            for angle in [0., 45., 90.] {
                ui.selectable_value(axis, angle, format!("{angle}°"));
            }
        });
    }
}

fn arms(ui: &mut Ui, e: &mut Experiment, nm: f64) {
    use Demo::*;
    if !matches!(e.kind, Rings | Etalon) {
        ui.checkbox(&mut e.bright_port, "Complementary port");
        ui.add(Slider::new(&mut e.arm_deg, -90.0..=90.).text("Arm B rotation °"));
        number(
            ui,
            "Arm B plate at 45°",
            &mut e.retardance_nm,
            -1e6..=1e6,
            " nm",
            1.,
        );
    }
    if e.kind == Rings {
        number(ui, "Surface radius", &mut e.focal_mm, 1.0..=1e6, " mm", 1.);
    } else {
        ui.add(
            Slider::new(&mut e.reflectivity, 0.0..=0.9999)
                .max_decimals(4)
                .text("Reflectivity"),
        );
    }
    number(ui, "Tilt", &mut e.tilt_mrad, -500.0..=500., " mrad", 0.01);
    ui.add(Slider::new(&mut e.angle_deg, -180.0..=180.).text("Direction °"));
    let opd = e.opd_mm(0., 0.);
    ui.label(format!(
        "Central OPD {:+.4} µm · {:.3} waves",
        opd * 1e3,
        opd * 1e6 / nm
    ));
    if e.kind == Etalon {
        etalon::gap(ui, e, nm);
    } else if e.kind.arms() {
        ui.label(format!("Coherence |γ| {:.3}", e.coherence(opd)));
        ui.weak("Beam controls spatial and temporal coherence. Each reflected splitter amplitude carries a quarter-cycle phase.");
    }
}

fn screen(ui: &mut Ui, e: &mut Experiment, nm: f64) {
    use Demo::*;
    if e.kind != Hologram {
        number(
            ui,
            if matches!(e.kind, Young | Slit) {
                "Half length"
            } else {
                "Radius"
            },
            &mut e.radius_mm,
            1e-7..=1e4,
            " mm",
            0.003,
        );
    }
    if matches!(e.kind, Young | Slit | Grating) {
        number(ui, "Slit width", &mut e.slit_mm, 1e-7..=1e4, " mm", 0.001);
    }
    if matches!(e.kind, Young | Grating | Speckle) {
        number(
            ui,
            match e.kind {
                Young => "Separation",
                Grating => "Period",
                _ => "Cell width",
            },
            &mut e.period_mm,
            1e-7..=1e4,
            " mm",
            0.001,
        );
    }
    match e.kind {
        Blades => {
            ui.add(Slider::new(&mut e.blades, 3..=24).text("Blades"));
        }
        ZonePlate => {
            number(ui, "Design focus", &mut e.focal_mm, 0.1..=1e4, " mm", 0.1);
            number(ui, "Design λ", &mut e.design_nm, 200.0..=3000., " nm", 1.);
            if ui.button("Go to nominal focus").clicked() {
                e.distance_mm = e.focal_mm * e.design_nm / nm;
            }
        }
        Hologram => {
            number(
                ui,
                "Recording distance",
                &mut e.focal_mm,
                0.01..=1e4,
                " mm",
                0.1,
            );
            number(
                ui,
                "Reference tilt",
                &mut e.tilt_mrad,
                -500.0..=500.,
                " mrad",
                0.1,
            );
            if ui.button("Reconstruct at recording distance").clicked() {
                e.distance_mm = e.focal_mm;
            }
        }
        Modulator => {
            ui.label("Amplitude");
            ui.text_edit_singleline(&mut e.amplitude);
            ui.label("Phase");
            ui.text_edit_singleline(&mut e.phase);
            formula_hint(ui);
        }
        Stress => number(
            ui,
            "Rim retardance",
            &mut e.retardance_nm,
            -1e6..=1e6,
            " nm",
            10.,
        ),
        Speckle => {
            ui.add(DragValue::new(&mut e.seed).prefix("Screen seed "));
        }
        _ => {}
    }
    if !matches!(e.kind, Airy | Poisson | ZonePlate) {
        ui.add(Slider::new(&mut e.angle_deg, -180.0..=180.).text("Rotate °"));
    }
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut e.model, Propagation::Fresnel, "Fresnel");
        ui.selectable_value(&mut e.model, Propagation::Angular, "Angular");
        ui.selectable_value(&mut e.model, Propagation::BandLimited, "Band-limited");
        if e.kind != Hologram {
            ui.selectable_value(&mut e.model, Propagation::FarField, "Far field");
        }
    });
    if e.model == Propagation::FarField {
        let scale = nm * 1e-6 * e.distance_mm;
        let prediction = match e.kind {
            Young | Grating => Some(("Period", scale / e.period_mm)),
            Slit => Some(("First zero", scale / e.slit_mm)),
            Airy => Some(("First dark radius", 0.61 * scale / e.radius_mm)),
            _ => None,
        };
        if let Some((name, value)) = prediction {
            ui.label(format!("{name} · {value:.4} mm"));
        }
    }
    if !matches!(e.kind, Stress | Hologram) {
        aberrations(ui, &mut e.aberration);
    }
}

fn beam_description(ui: &mut Ui, s: &mut Settings) {
    if s.object_beam {
        ui.label(s.input.title());
        if s.input.independent() || s.coherent < 1. {
            ui.weak("Choose a coherent input for this experiment.");
        }
        if !s.input.independent()
            && s.coherent < 1.
            && ui.button("Set coherent share to 1").clicked()
        {
            s.coherent = 1.;
        }
    } else {
        ui.weak(
            if s.mode == Mode::Experiment
                && matches!(
                    s.experiment.kind,
                    Demo::Poisson | Demo::Speckle | Demo::Modulator
                )
            {
                "Gaussian beam with a 1/e amplitude radius of 28% of the object width."
            } else {
                "Uniform plane wave within the physical object window."
            },
        );
    }
}
