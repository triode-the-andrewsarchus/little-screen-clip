use super::*;

impl Bench {
    pub fn inspector(&mut self, ui: &mut Ui) {
        if self.project.imaging.active {
            if self.page == imaging::Page::Camera {
                self.project.imaging.camera.controls(ui);
                ui.separator();
            } else if self.page == imaging::Page::Spectrum {
                self.project.imaging.spectrum.controls(ui);
                if !self.project.rgb && ui.button("Use full spectrum").clicked() {
                    self.project.rgb = true;
                }
            } else if self.page == imaging::Page::Ghosts {
                self.project.imaging.stray.controls(ui);
            } else {
                self.project.imaging.controls(ui);
            }
        }
        if self.project.imaging.active
            && let Some(p) = self.project.scene.get_mut(self.selected)
            && p.refractive()
        {
            let n = p.ior(546.1);
            if self.page == imaging::Page::Ghosts {
                ui.weak(format!("{}  {}", self.selected + 1, p.name()));
                p.film.controls(ui, n);
                ui.separator();
            } else {
                ui.collapsing("Thin films", |ui| p.film.controls(ui, n));
            }
        }
        if self.project.imaging.active
            && self.page == imaging::Page::Spectrum
            && let Some(p) = self.project.scene.get_mut(self.selected)
        {
            if matches!(p.kind, Source | Filter | Thick | Slab) {
                ui.weak(format!("{}   {}", self.selected + 1, p.name()));
                p.light.curve.controls(ui);
            } else {
                ui.weak("Select a source, filter or glass to edit its spectrum.");
            }
        }
        let scene = &self.project.scene;
        if let Some(&p) = scene.get(self.selected) {
            let label = |i: usize, p: &Part| format!("{}   {}", i + 1, p.name());
            egui::ComboBox::from_id_salt("component")
                .selected_text(label(self.selected, &p))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for (i, p) in scene.iter().enumerate() {
                        ui.selectable_value(&mut self.selected, i, label(i, p));
                    }
                });
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        p.kind != Plate && self.project.scene.len() < MAX_PARTS,
                        egui::Button::new("Duplicate"),
                    )
                    .clicked()
                {
                    self.insert(p, true);
                }
                if ui.button("Remove").on_hover_text("Delete").clicked() {
                    self.remove();
                }
                ui.weak(format!("{} / {MAX_PARTS}", self.project.scene.len()));
            });
            ui.separator();
            let nm = if self.project.rgb {
                546.1
            } else {
                self.project.nm
            };
            if let Some(p) = self.project.scene.get_mut(self.selected) {
                let start = p.pos;
                ui.push_id((self.selected, p.name()), |ui| {
                    properties(ui, p, nm, self.capture.source().is_some());
                    ui.horizontal(|ui|{
                        ui.label("Move group");
                        ui.add(egui::DragValue::new(&mut p.group).range(0..=32).custom_formatter(|v,_|if v==0.{"None".to_owned()}else{format!("{}",v as u8)}))
                            .on_hover_text("Components with the same nonzero number move together. Double-click to type.");
                    });
                });
                if p.pos != start {
                    let target = std::mem::replace(&mut p.pos, start);
                    self.project.move_component(self.selected, target);
                }
            }
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.project.rgb, true, "RGB");
            ui.selectable_value(&mut self.project.rgb, false, "Single wavelength");
        });
        if !self.project.rgb {
            field(
                ui,
                "Wavelength",
                &mut self.project.nm,
                380.0..=780.,
                "nm",
                1.,
            );
        }
        ui.add(
            egui::Slider::new(&mut self.project.count, 2..=20)
                .custom_formatter(|n, _| format!("{}", 2 * n as usize + 1))
                .custom_parser(|text| text.parse::<usize>().ok().map(|n| (n / 2) as f64))
                .text("Rays per fan"),
        );
    }
}
fn properties(ui: &mut Ui, p: &mut Part, nm: f64, measured: bool) {
    field(ui, "X", &mut p.pos.x, -10000.0..=10000., "mm", 0.5);
    field(ui, "Y", &mut p.pos.y, -10000.0..=10000., "mm", 0.5);
    field(ui, "Tilt", &mut p.angle, -180.0..=180., "°", 0.5);
    if p.kind == Source {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut p.emission, Emission::Photo, "Photo");
            ui.selectable_value(&mut p.emission, Emission::Collimated, "Parallel");
            ui.selectable_value(&mut p.emission, Emission::Point, "Point");
        });
    }
    if p.kind == Source && p.emission == Emission::Point {
        field(ui, "Half-angle", &mut p.half_angle, 1.0..=75., "°", 0.1);
    } else {
        field(
            ui,
            if p.kind == Stop {
                "Opening radius"
            } else {
                "Half height"
            },
            &mut p.half,
            1.0..=500.,
            "mm",
            0.2,
        );
    }
    if matches!(p.kind, Thick | Slab) {
        field(ui, "Center thickness", &mut p.thick, 1.0..=200., "mm", 0.2);
    }
    if p.kind == Thick {
        prescription::editor(ui, p);
    }
    match p.kind {
        Thick if p.lens.is_some() => {}
        Thick | Mirror => {
            field(ui, "Radius", &mut p.radius, 5.0..=5000., "mm", 0.5);
            ui.checkbox(
                &mut p.negative,
                if p.kind == Thick {
                    "Biconcave"
                } else {
                    "Convex"
                },
            );
            if p.curv().abs() > p.radius {
                ui.weak(format!(
                    "Using {:.2} mm radius to fit this height.",
                    p.curv().abs()
                ));
            }
        }
        Prism => field(ui, "Apex", &mut p.apex, 10.0..=100., "°", 0.5),
        Thin => {
            field(ui, "Focal length", &mut p.focal, 5.0..=2000., "mm", 0.5);
            ui.checkbox(&mut p.negative, "Diverging");
        }
        _ => optical_controls(ui, p, measured),
    }
    if p.refractive() {
        material(ui, p, nm);
    }
}
fn material(ui: &mut Ui, p: &mut Part, nm: f64) {
    ui.separator();
    if p.lens.is_none() {
        choose_glass(ui, p);
    }
    if p.index_offset != 0. {
        field(
            ui,
            "Index offset",
            &mut p.index_offset,
            -0.1..=0.1,
            "",
            0.0001,
        );
    }
    if p.glass == catalog::CUSTOM {
        field(ui, "Index at d", &mut p.light.nd, 1.0..=3., "", 0.0001);
        field(ui, "Abbe number", &mut p.light.abbe, 5.0..=150., "", 0.1);
    } else if p.glass == 3 {
        ui.weak("Illustrative yellowing and dispersion. Adjust transmission for age.");
    }
    value(
        ui,
        &format!("Index · {nm:.0} nm"),
        format!("{:.5}", p.ior(nm)),
    );
    tint(ui, p, "Transmission per 10 mm");
}
fn tint(ui: &mut Ui, p: &mut Part, label: &str) {
    ui.horizontal(|ui| {
        ui.strong(label);
        let [r, g, b] = p.light.tint;
        let (rect, _) = ui.allocate_exact_size(vec2(42., 19.), Sense::hover());
        ui.painter()
            .rect_filled(rect, 3., Color32::from_rgb(r, g, b));
    });
    for (v, label) in p.light.tint.iter_mut().zip(["Red", "Green", "Blue"]) {
        ui.add(egui::Slider::new(v, 0..=255).text(label));
    }
}
fn optical_controls(ui: &mut Ui, p: &mut Part, measured: bool) {
    match p.kind {
        Source => emitter(ui, p, measured),
        Plate => field(ui, "Exposure", &mut p.light.power, 0.0..=16., "×", 0.02),
        Filter | Dichroic => tint(ui, p, "Transmission · RGB"),
        Slide => {
            ui.checkbox(&mut p.negative, "Negative");
            ui.weak("Light passing through samples the photo. Use a parallel beam for a sharp contact print.");
        }
        Splitter => {
            ui.add(egui::Slider::new(&mut p.light.split, 0.0..=1.).text("Reflected"));
        }
        CopyBeam => {
            ui.weak("Active · full power passes straight through and a second beam reflects.");
        }
        Depolarizer => {
            ui.weak("Removes polarization while preserving intensity.");
        }
        PolarSplit | Retarder | Polarizer | Rotator => polarization(ui, p),
        _ => {}
    }
}
fn emitter(ui: &mut Ui, p: &mut Part, measured: bool) {
    if p.emission == Emission::Photo {
        field(
            ui,
            "Emission cone ±",
            &mut p.half_angle,
            1.0..=75.,
            "°",
            0.1,
        );
        ui.checkbox(&mut p.negative, "Negative");
    }
    field(ui, "Brightness", &mut p.light.power, 0.0..=16., "×", 0.02);
    ui.separator();
    if measured && p.emission == Emission::Photo {
        ui.strong("Measured linear polarization");
        ui.weak("Strength and axis come from the four CPL shots. Circular polarization is assumed zero.");
        tint(ui, p, "Source color");
        return;
    }
    ui.strong("Emitted polarization");
    ui.add(egui::Slider::new(&mut p.light.degree, 0.0..=1.).text("Degree"));
    if p.light.degree > 0. {
        if p.emission == Emission::Photo {
            ui.checkbox(&mut p.light.highlights,"Weight by brightness").on_hover_text("Simulate polarized highlights using photo luminance. Shadows stay less polarized.");
        }
        polarization(ui, p);
        field(
            ui,
            "Ellipticity",
            &mut p.light.ellipticity,
            -45.0..=45.,
            "°",
            0.25,
        );
        ui.weak("0° linear · ±45° circular. Axis sweep varies from center to edge.");
    }
    tint(ui, p, "Source color");
}
fn polarization(ui: &mut Ui, p: &mut Part) {
    let l = &mut p.light;
    let label = match p.kind {
        Retarder => "Fast axis",
        Rotator => "Rotation",
        PolarSplit => "Pass axis",
        _ => "Axis",
    };
    field(ui, label, &mut l.axis, -180.0..=180., "°", 0.5);
    if p.kind == Polarizer {
        field(ui, "Crossed leakage", &mut l.leakage, 0.0..=1., "", 0.0001);
    }
    if p.kind == Retarder {
        let mut material = l.thickness_um > 0.;
        if ui
            .checkbox(&mut material, "Use birefringent material")
            .changed()
        {
            if material {
                l.thickness_um =
                    (l.delay / (1000. * l.birefringence.abs().max(0.00001))).clamp(0.01, 5000.);
            } else {
                l.thickness_um = 0.;
            }
        }
        if material {
            field(
                ui,
                "Thickness",
                &mut l.thickness_um,
                0.01..=5000.,
                " µm",
                0.1,
            );
            field(ui, "Δn", &mut l.birefringence, -1.0..=1., "", 0.0001);
            field(ui, "Mean index", &mut l.nd, 1.0..=3., "", 0.001);
            ui.weak(format!(
                "Normal delay {:.2} nm",
                l.thickness_um * l.birefringence * 1000.
            ));
        } else {
            ui.horizontal_wrapped(|ui| {
                for (n, title) in [(137.5, "¼ wave"), (275., "½ wave"), (550., "Full wave")] {
                    if ui.selectable_label(l.delay == n, title).clicked() {
                        l.delay = n;
                    }
                }
            });
            field(ui, "Optical delay", &mut l.delay, 0.0..=10000., "nm", 1.);
        }
        field(
            ui,
            "Delay at edge ±",
            &mut l.gradient,
            -4000.0..=4000.,
            "nm",
            1.,
        );
        ui.weak("Delay = Δn × thickness. Wave fractions at 550 nm. View between polarizers to see color.");
    } else if p.kind != PolarSplit {
        field(ui, "Axis sweep ±", &mut l.gradient, -180.0..=180., "°", 0.5);
    }
}

pub(super) fn choose_glass(ui: &mut Ui, p: &mut Part) {
    let before = p.glass;
    catalog::select(ui, &mut p.glass, true);
    if before != p.glass {
        if p.glass == catalog::CUSTOM {
            let prev = Part {
                glass: before,
                ..*p
            };
            p.light.nd = prev.ior(587.56);
            p.light.abbe = (p.light.nd - 1.) / (prev.ior(486.1) - prev.ior(656.3));
        } else {
            p.light.tint = if p.glass == 3 {
                [250, 199, 95]
            } else {
                [255; 3]
            };
        }
    }
}
