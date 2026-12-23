mod stress;
use super::controls::{reset_drag, reset_field, reset_slider, section, slider_double_clicked};
use super::*;

impl Bench {
    fn imaging_controls(&mut self, ui: &mut Ui) {
        let settings = &mut self.project.imaging;
        let pupil_active = settings.blades > 0 || settings.squeeze < 1. || settings.rays != 48;
        section(
            ui,
            "drawer_pupil",
            "Pupil & bokeh",
            &format!(
                "{} · {} rays",
                if settings.blades == 0 {
                    "Round".to_owned()
                } else {
                    format!("{} blades", settings.blades)
                },
                settings.rays
            ),
            pupil_active,
            true,
            |ui| settings.pupil_controls(ui),
        );
        section(
            ui,
            "drawer_depth",
            "Depth from photo · DA3",
            &if settings.depth {
                format!("{:.0} mm span", settings.span)
            } else {
                "Off".to_owned()
            },
            settings.depth,
            settings.depth,
            |ui| settings.depth_controls(ui),
        );
        self.spectrum_controls(ui);
        let settings = &mut self.project.imaging;
        section(
            ui,
            "drawer_camera",
            "Camera & sensor",
            if settings.camera.active {
                "Active"
            } else {
                "Off"
            },
            settings.camera.active,
            false,
            |ui| settings.camera.controls(ui),
        );
        let stray_active = settings.stray.active
            || settings.stray.only.is_some()
            || settings.stray.scatter > 0.
            || settings.stray.barrel > 0.;
        section(
            ui,
            "drawer_ghosts",
            "Stray light",
            &if stray_active {
                format!("{:.0}×", settings.stray.boost)
            } else {
                "Off".to_owned()
            },
            stray_active,
            self.page == imaging::Page::Ghosts,
            |ui| settings.stray.controls(ui),
        );
    }

    fn spectrum_controls(&mut self, ui: &mut Ui) {
        let settings = &mut self.project.imaging;
        let full_rgb = self.project.rgb;
        let mut enable_rgb = false;
        let selected_curve_active = self
            .project
            .scene
            .get(self.selected)
            .is_some_and(|p| p.light.spectral || p.light.curve != imaging::Curve::default());
        let spectrum_active = settings.spectrum != Default::default() || selected_curve_active;
        section(
            ui,
            "drawer_spectrum",
            "Spectrum",
            if spectrum_active { "Custom" } else { "Default" },
            spectrum_active,
            false,
            |ui| {
                settings.spectrum.controls(ui);
                if !full_rgb && ui.button("Use full spectrum").clicked() {
                    enable_rgb = true;
                }
                if let Some(p) = self.project.scene.get_mut(self.selected) {
                    if matches!(p.kind, Source | Filter | Dichroic)
                        || p.refractive() && p.crystal.is_none()
                    {
                        ui.weak(format!("{}   {}", self.selected + 1, p.name()));
                        if p.light.spectral {
                            ui.weak("Edit the spectrum on the Part tab.");
                        } else if ui.button("Enable custom spectrum on this part").clicked() {
                            enable_spectrum(p);
                            enable_rgb = true;
                        }
                        if p.light.curve != imaging::Curve::default() {
                            p.light.curve.controls(ui);
                        }
                    } else {
                        ui.weak("Select a source, filter, dichroic or glass to edit its spectrum.");
                    }
                }
            },
        );
        if enable_rgb {
            self.project.rgb = true;
        }
    }

    fn coating_controls(&mut self, ui: &mut Ui, nm: f64) {
        let selected = self.selected;
        let Some(p) = self
            .project
            .scene
            .get_mut(selected)
            .filter(|p| p.coatable() || p.reflector() && p.finish.metal)
        else {
            return;
        };
        let active = p.film != imaging::Stack::default();
        let mut copy = false;
        let mut wavelength = None;
        let summary = if active { "Coated" } else { "Bare" };
        section(
            ui,
            ("drawer_films", selected),
            "Thin films",
            summary,
            active,
            self.page == imaging::Page::Ghosts,
            |ui| {
                let mut stack = p.film;
                (copy, wavelength) = ui.push_id(selected, |ui| stack.controls(ui, p, nm)).inner;
                p.film = stack;
            },
        );
        if let Some(line) = wavelength {
            self.project.nm = line;
            self.project.rgb = false;
        }
        if copy {
            let film = p.film;
            let layers = p.spectra.layers.clone();
            for part in self.project.scene.iter_mut().filter(|p| p.coatable()) {
                part.film = film;
                part.spectra.layers.clone_from(&layers);
            }
        }
    }

    fn has_active_trace(&self) -> bool {
        self.preview.has_trace()
            || (self.page == imaging::Page::Diagram && self.ray_inspector.target.is_some())
    }

    pub fn inspector(&mut self, ui: &mut Ui) {
        let tracing = self.has_active_trace();
        if tracing && !self.was_tracing {
            self.inspector_tab = InspectorTab::Trace;
        } else if !tracing && self.was_tracing && self.inspector_tab == InspectorTab::Trace {
            self.inspector_tab = InspectorTab::Part;
        }
        self.was_tracing = tracing;

        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.inspector_tab, InspectorTab::Part, "Part");
            ui.selectable_value(&mut self.inspector_tab, InspectorTab::Bench, "Bench");
            if tracing {
                ui.selectable_value(&mut self.inspector_tab, InspectorTab::Trace, "Trace · on");
                if ui
                    .small_button("×")
                    .on_hover_text("Clear active trace")
                    .clicked()
                {
                    self.preview.unpin_detector();
                    self.ray_inspector.target = None;
                    self.inspector_tab = InspectorTab::Part;
                }
            }
        });
        ui.separator();
        ui.spacing_mut().item_spacing.y = 6.;

        match self.inspector_tab {
            InspectorTab::Part => self.selected_controls(ui),
            InspectorTab::Bench => {
                self.trace_settings(ui);
                self.paraxial_report(ui);
                if self.project.imaging.active {
                    self.imaging_controls(ui);
                }
            }
            InspectorTab::Trace => {
                if !self.preview.detector_panel(ui) && self.page == imaging::Page::Diagram {
                    self.ray_inspector.show(ui, &mut self.project.scene);
                }
                if !self.has_active_trace() {
                    self.inspector_tab = InspectorTab::Part;
                    ui.weak("Click a ray or plate pixel to inspect it. Ctrl-click a component to trace its surface.");
                }
            }
        }
    }

    fn selected_controls(&mut self, ui: &mut Ui) {
        let count = self.project.scene.len();
        if count == 0 {
            ui.weak("Add a component from the top bar to begin.");
            return;
        }
        let current_label = self
            .project
            .scene
            .get(self.selected)
            .map(|p| format!("{} · {}", self.selected + 1, p.name()))
            .unwrap_or_default();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(count > 1, egui::Button::new("<").small())
                .on_hover_text("Previous part (Shift+Tab)")
                .clicked()
            {
                self.selected = (self.selected + count - 1) % count;
            }
            egui::ComboBox::from_id_salt("bench-part-selector")
                .width((ui.available_width() - 56.).max(120.))
                .selected_text(current_label)
                .show_ui(ui, |ui| {
                    for (idx, part) in self.project.scene.iter().enumerate() {
                        ui.selectable_value(
                            &mut self.selected,
                            idx,
                            format!("{} · {}", idx + 1, part.name()),
                        );
                    }
                })
                .response
                .accessible_name("Selected component");
            if ui
                .add_enabled(count > 1, egui::Button::new(">").small())
                .on_hover_text("Next part (Tab)")
                .clicked()
            {
                self.selected = (self.selected + 1) % count;
            }
        });
        let Some(p) = self.project.scene.get_mut(self.selected) else {
            return;
        };
        let (duplicate, remove) = ui
            .horizontal_wrapped(|ui| {
                let duplicate = ui
                    .add_enabled(
                        p.kind != Plate && count < MAX_PARTS,
                        egui::Button::new("Duplicate"),
                    )
                    .on_hover_text("Duplicate along +X (Ctrl+D)")
                    .clicked();
                ui.toggle_value(&mut p.muted, "Bypass")
                    .on_hover_text("Temporarily bypass this component (M)");
                let remove = ui
                    .button("Remove")
                    .on_hover_text("Delete / Backspace")
                    .clicked();
                (duplicate, remove)
            })
            .inner;
        if duplicate {
            let copy = p.clone();
            self.insert(copy, true);
        } else if remove {
            self.remove();
        }
        let nm = if self.project.rgb {
            546.1
        } else {
            self.project.nm
        };
        self.edit_selection(ui, nm);
    }

    fn edit_selection(&mut self, ui: &mut Ui, nm: f64) {
        let source = self
            .capture
            .source()
            .and_then(|s| s.map)
            .map(|m| m.source_name());
        let selected = self.selected;
        let Some(p) = self.project.scene.get_mut(selected) else {
            return;
        };
        let start = p.pos;
        let mut enable_rgb = false;
        let probe = p.kind == Probe;
        let mirror = p.reflector();
        let show_limits = p.kind == Source;
        let show_finish = mirror || p.kind == Diffuser || p.coatable();
        ui.push_id((selected, p.name()), |ui| {
            let mut defaults = Part::new(p.kind, p.pos.x);
            defaults.emission = p.emission;
            transform_controls(ui, p, &defaults, selected);
            section(
                ui,
                ("optics_geom", selected),
                "Optics & geometry",
                p.name(),
                false,
                true,
                |ui| {
                    properties(ui, p, nm, source, &mut enable_rgb);
                },
            );
            if p.refractive() {
                let mat_dirty =
                    p.index_offset != 0. || p.crystal.is_some() || p.glass != defaults.glass;
                let mat_summary = if p.crystal.is_some() {
                    "Crystal".to_owned()
                } else {
                    format!("n {:.4}", p.ior(nm))
                };
                section(
                    ui,
                    ("material", selected),
                    "Material & color",
                    &mat_summary,
                    mat_dirty,
                    true,
                    |ui| {
                        material(ui, p, &defaults, nm, &mut enable_rgb);
                    },
                );
            }
            if show_finish {
                finish_controls(ui, p, selected, nm, mirror);
            }
            if show_limits {
                section(
                    ui,
                    ("limits", selected),
                    "Fresnel paths & limits",
                    "",
                    false,
                    false,
                    |ui| p.limits.controls(ui),
                );
            }
        });
        if p.pos != start {
            let target = std::mem::replace(&mut p.pos, start);
            self.project.move_component(selected, target);
        }
        self.project.rgb |= enable_rgb;
        if probe {
            self.probe_readout(ui, nm);
        }
        self.coating_controls(ui, nm);
    }

    fn probe_readout(&self, ui: &mut Ui, nm: f64) {
        let traced = self.project.traced_scene();
        let probe_res = super::probe::measure(
            &traced,
            self.selected,
            nm,
            self.project.rgb,
            self.project.count,
        );
        let summary = probe_res
            .as_ref()
            .filter(|r| r.hits > 0)
            .map(|r| format!("{:.1} mm · {:.0}%", r.width_mm, r.flux_pct))
            .unwrap_or_else(|| "No rays".to_owned());
        section(
            ui,
            ("probe-readout", self.selected),
            "Beam probe readout",
            &summary,
            false,
            true,
            |ui| {
                let Some(r) = probe_res.filter(|r| r.hits > 0) else {
                    ui.weak("No rays currently cross this probe line.");
                    return;
                };
                value(ui, "Beam width", format!("{:.2} mm", r.width_mm));
                value(ui, "RMS waist", format!("{:.2} mm", r.rms_waist_mm));
                value(ui, "Centroid Y", format!("{:+.2} mm", r.centroid_y_mm));
                value(ui, "Passing flux", format!("{:.1}%", r.flux_pct));
                if self.project.rgb {
                    value(
                        ui,
                        "RGB mix",
                        format!(
                            "{:.0}% / {:.0}% / {:.0}%",
                            r.rgb_pct[0], r.rgb_pct[1], r.rgb_pct[2]
                        ),
                    );
                }
            },
        );
    }
    fn trace_settings(&mut self, ui: &mut Ui) {
        let has_spectral = spectrum::uses_spectral(&self.project.scene);
        let summary = if self.project.rgb {
            format!("RGB · {} rays", 2 * self.project.count + 1)
        } else {
            format!(
                "{:.0} nm · {} rays",
                self.project.nm,
                2 * self.project.count + 1
            )
        };
        section(
            ui,
            "bench-ray-trace",
            "Ray tracing",
            &summary,
            !self.project.rgb || self.project.count != 3,
            true,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(
                        &mut self.project.rgb,
                        true,
                        if has_spectral {
                            "RGB / Spectrum"
                        } else {
                            "RGB"
                        },
                    );
                    ui.selectable_value(&mut self.project.rgb, false, "Single wavelength");
                });
                if has_spectral && !self.project.rgb {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            "Single-λ traces one wavelength only.",
                        );
                        if ui.small_button("Switch to RGB / Spectrum").clicked() {
                            self.project.rgb = true;
                        }
                    });
                }
                if !self.project.rgb {
                    reset_field(
                        ui,
                        "Wavelength",
                        &mut self.project.nm,
                        550.,
                        380.0..=780.,
                        "nm",
                        1.,
                    );
                }
                let rays_resp = ui.add(
                    egui::Slider::new(&mut self.project.count, 2..=20)
                        .custom_formatter(|n, _| format!("{}", 2 * n as usize + 1))
                        .custom_parser(|text| text.parse::<usize>().ok().map(|n| (n / 2) as f64))
                        .text("Rays per fan"),
                );
                if slider_double_clicked(ui, &rays_resp) {
                    self.project.count = 3;
                }
                if self.project.count != 3 {
                    rays_resp.on_hover_text("Double-click to reset (7 rays)");
                }
                if self.glow {
                    let exp_resp = ui.add(
                        egui::Slider::new(&mut self.glow_exposure, 0.25..=4.0)
                            .logarithmic(true)
                            .text("Glow exposure"),
                    );
                    if slider_double_clicked(ui, &exp_resp) {
                        self.glow_exposure = 1.0;
                    }
                    if (self.glow_exposure - 1.0).abs() > 1e-3 {
                        exp_resp.on_hover_text("Double-click to reset (1.0)");
                    }
                }
            },
        );
        let env_active = (self.project.temp_c - 20.0).abs() > 1e-3
            || (self.project.pressure_kpa - 101.325).abs() > 1e-3;
        section(
            ui,
            "drawer_env",
            "Environment · Edlén air",
            &format!(
                "{:.0} °C · {:.1} kPa",
                self.project.temp_c, self.project.pressure_kpa
            ),
            env_active,
            false,
            |ui| {
                reset_field(
                    ui,
                    "Temperature",
                    &mut self.project.temp_c,
                    20.0,
                    -60.0..=120.,
                    " °C",
                    0.5,
                );
                reset_field(
                    ui,
                    "Pressure",
                    &mut self.project.pressure_kpa,
                    101.325,
                    10.0..=200.,
                    " kPa",
                    0.5,
                );
                let ref_nm = if self.project.rgb {
                    587.56
                } else {
                    self.project.nm
                };
                let n_air = catalog::edlen_air_index(
                    ref_nm,
                    self.project.temp_c,
                    self.project.pressure_kpa,
                );
                value(ui, "Air index", format!("{n_air:.6}"));
            },
        );
    }
    fn paraxial_report(&self, ui: &mut Ui) {
        let traced_scene = self.project.traced_scene();
        let paraxial_nm = if self.project.rgb {
            587.56
        } else {
            self.project.nm
        };
        if let Some(report) = super::paraxial::analyze(&traced_scene, paraxial_nm) {
            let efl_text = report
                .efl
                .map(|x| format!("EFL {x:.1} mm"))
                .unwrap_or_else(|| "Afocal".to_owned());
            section(
                ui,
                "drawer_paraxial",
                "Paraxial ABCD specs",
                &efl_text,
                false,
                true,
                |ui| {
                    let fmt_opt = |v: Option<f64>, unit: &str| {
                        v.map(|x| format!("{x:.2}{unit}"))
                            .unwrap_or_else(|| "∞".to_owned())
                    };
                    value(ui, "EFL", fmt_opt(report.efl, " mm"));
                    value(ui, "BFL", fmt_opt(report.bfl, " mm"));
                    value(ui, "FFL", fmt_opt(report.ffl, " mm"));
                    if let Some(fno) = report.f_number {
                        value(ui, "Working f/#", format!("f/{fno:.2}"));
                    }
                    if let Some(na) = report.na {
                        value(ui, "Numerical aperture", format!("{na:.4}"));
                    }
                    if let Some(mag) = report.magnification {
                        value(ui, "Magnification", format!("{mag:+.3}×"));
                    }
                    value(ui, "Petzval sum", format!("{:+.5} /mm", report.petzval_sum));
                    if let Some(tot) = report.total_track {
                        value(ui, "Total track", format!("{tot:.1} mm"));
                    }
                },
            );
        }
    }
}
fn transform_controls(ui: &mut Ui, p: &mut Part, defaults: &Part, selected: usize) {
    let xform_dirty = p.pos.y != 0.
        || (p.angle - defaults.angle).abs() > 1e-6
        || (p.half - defaults.half).abs() > 1e-6
        || p.group != 0;
    section(
        ui,
        ("xform", selected),
        "Transform & aperture",
        &format!("X {:.1} · Tilt {:.1}°", p.pos.x, p.angle),
        xform_dirty,
        true,
        |ui| {
            reset_field(ui, "X", &mut p.pos.x, 0., -10000.0..=10000., "mm", 0.5);
            reset_field(ui, "Y", &mut p.pos.y, 0., -10000.0..=10000., "mm", 0.5);
            reset_field(
                ui,
                "Tilt",
                &mut p.angle,
                defaults.angle,
                -180.0..=180.,
                "°",
                0.5,
            );
            if !matches!(p.kind, GlassShape)
                && !(p.kind == Source
                    && matches!(p.emission, Emission::Point | Emission::SingleRay))
            {
                let min_half = p.min_half();
                reset_field(
                    ui,
                    if p.kind == Stop {
                        "Opening radius"
                    } else {
                        "Half height"
                    },
                    &mut p.half,
                    defaults.half,
                    min_half..=500.,
                    "mm",
                    0.2,
                );
            }
            if matches!(p.kind, Thick | Slab | Grin | Fresnel) {
                reset_field(
                    ui,
                    "Center thickness",
                    &mut p.thick,
                    defaults.thick,
                    1.0..=200.,
                    "mm",
                    0.2,
                );
            }
            ui.horizontal(|ui| {
                reset_drag(ui, "Move group", &mut p.group, 0, |v| {
                    v.range(0..=32).custom_formatter(|v, _| {
                        if v == 0. {
                            "None".to_owned()
                        } else {
                            format!("{}", v as u8)
                        }
                    })
                })
                .on_hover_text(
                    "Components with the same nonzero number move together. Double-click to type.",
                );
            });
        },
    );
}

fn finish_controls(ui: &mut Ui, p: &mut Part, selected: usize, nm: f64, mirror: bool) {
    let finish_dirty = p.finish.roughness > 0. || p.finish.metal;
    section(
        ui,
        ("finish", selected),
        "Surface finish",
        if p.finish.metal {
            "Metallic"
        } else {
            "Polished"
        },
        finish_dirty,
        false,
        |ui| {
            p.finish.controls(ui, mirror, p.kind == Diffuser);
            if mirror && p.finish.metal {
                material::constants(ui, material::Medium::Opaque, &mut p.spectra.bulk[0], nm);
                if p.spectra.bulk[0].is_none() {
                    p.finish.bands(ui);
                }
            }
        },
    );
}

fn enable_spectrum(p: &mut Part) {
    if p.light.spd.is_default() && p.light.tint != [255, 255, 255] {
        p.light.spd = spectrum::SpectralCurve::from_rgb_tint(p.light.tint);
    }
    p.light.spectral = true;
}

fn tint_swatches(ui: &mut Ui, tint: &mut [u8; 3]) {
    let gap = ui.spacing().item_spacing.x;
    let columns = if ui.available_width() >= 4. * 72. + 3. * gap {
        4
    } else {
        3
    };
    let width = (ui.available_width() + gap) / columns as f32 - gap;
    for row in GEL_PRESETS.chunks(columns) {
        ui.horizontal(|ui| {
            for &(name, rgb) in row {
                let [r, g, b] = rgb;
                let selected = *tint == rgb;
                let mut button =
                    egui::Button::new(egui::RichText::new(format!("   {name}")).small())
                        .min_size(vec2(width, ui.spacing().interact_size.y))
                        .fill(ui.visuals().faint_bg_color);
                if selected {
                    button = button.stroke(Stroke::new(1.5, ui.visuals().strong_text_color()));
                }
                let response = ui.add(button);
                let swatch = Rect::from_center_size(
                    egui::pos2(response.rect.left() + 11., response.rect.center().y),
                    vec2(12., 12.),
                );
                ui.painter()
                    .rect_filled(swatch, 2., Color32::from_rgb(r, g, b));
                ui.painter().rect_stroke(
                    swatch,
                    2.,
                    ui.visuals().widgets.noninteractive.bg_stroke,
                    egui::StrokeKind::Outside,
                );
                if response.clicked() {
                    *tint = rgb;
                }
            }
        });
    }
}

fn properties(ui: &mut Ui, p: &mut Part, nm: f64, measured: Option<&str>, enable_rgb: &mut bool) {
    let mut defaults = Part::new(p.kind, p.pos.x);
    defaults.emission = p.emission;
    if p.kind == Source {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut p.emission, Emission::Photo, "Photo");
            ui.selectable_value(&mut p.emission, Emission::Collimated, "Parallel");
            ui.selectable_value(&mut p.emission, Emission::Point, "Point");
            ui.selectable_value(&mut p.emission, Emission::SingleRay, "Single ray");
        });
    }
    if p.kind == Source && p.emission == Emission::Point {
        ui.horizontal_wrapped(|ui| {
            for (label, angle) in [("15°", 15.), ("45°", 45.), ("90°", 90.), ("360°", 180.)] {
                if ui
                    .selectable_label((p.half_angle - angle).abs() < 0.05, label)
                    .clicked()
                {
                    p.half_angle = angle;
                }
            }
        });
        reset_field(
            ui,
            "Half-angle",
            &mut p.half_angle,
            defaults.half_angle,
            1.0..=180.,
            "°",
            0.5,
        );
    }
    if p.kind == Thick {
        prescription::editor(ui, p, nm);
    }
    match p.kind {
        Thick if p.lens.is_some() => {}
        Thick | Mirror => {
            reset_field(
                ui,
                "Radius",
                &mut p.radius,
                defaults.radius,
                5.0..=5000.,
                "mm",
                0.5,
            );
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
            if p.kind == Mirror {
                ui.horizontal_wrapped(|ui| {
                    for (label, k) in [
                        ("Sphere", 0.),
                        ("Parabola", -1.),
                        ("Ellipse", -0.5),
                        ("Hyperbola", -2.),
                    ] {
                        if ui
                            .selectable_label((p.mirror_conic - k).abs() < 0.01, label)
                            .clicked()
                        {
                            p.mirror_conic = k;
                        }
                    }
                });
                reset_field(
                    ui,
                    "Conic constant",
                    &mut p.mirror_conic,
                    defaults.mirror_conic,
                    -10.0..=10.,
                    "",
                    0.05,
                );
            }
        }
        Prism => reset_field(
            ui,
            "Apex",
            &mut p.apex,
            defaults.apex,
            10.0..=100.,
            "°",
            0.5,
        ),
        GlassShape => custom_glass_controls(ui, p),
        Grin => p.gradient_controls(ui, nm),
        Thin | Fresnel => {
            reset_field(
                ui,
                "Focal length",
                &mut p.focal,
                defaults.focal,
                5.0..=2000.,
                "mm",
                0.5,
            );
            ui.checkbox(&mut p.negative, "Diverging");
            if p.kind == Fresnel {
                reset_slider(
                    ui,
                    &mut p.fresnel_zones,
                    defaults.fresnel_zones,
                    2..=32,
                    "Stepped zones",
                );
            }
        }
        _ => optical_controls(ui, p, &defaults, measured, enable_rgb),
    }
}
fn custom_glass_controls(ui: &mut Ui, p: &mut Part) {
    use super::custom_glass::{ContourNode, CustomGlass, parse_expr};
    let shape = p.custom_glass.get_or_insert_with(CustomGlass::default);
    let is_contour = matches!(shape, CustomGlass::Contour { .. });
    ui.horizontal(|ui| {
        if ui.selectable_label(is_contour, "Polygon / arcs").clicked() && !is_contour {
            *shape = CustomGlass::d_lens();
        }
        if ui
            .selectable_label(!is_contour, "Formula f(x) < y < g(x)")
            .clicked()
            && is_contour
        {
            *shape = CustomGlass::parabolic_lens();
        }
    });
    ui.horizontal_wrapped(|ui| {
        for (label, builder) in [
            ("D-lens", CustomGlass::d_lens as fn() -> CustomGlass),
            ("Crescent", CustomGlass::crescent),
            ("Pentaprism", CustomGlass::pentaprism),
            ("Right-angle", CustomGlass::right_angle_prism),
            ("Dove", CustomGlass::dove_prism),
            ("Porro", CustomGlass::porro_prism),
            ("Axicon", CustomGlass::axicon),
            ("Parabolic", CustomGlass::parabolic_lens),
            ("Sine wave", CustomGlass::sine_wave),
        ] {
            if ui.small_button(label).clicked() {
                *shape = builder();
            }
        }
    });
    match shape {
        CustomGlass::Contour { nodes } => {
            ui.weak("Drag circles for vertices, diamonds for arc bulge (double-click to flatten).");
            let mut remove_idx = None;
            let len = nodes.len();
            egui::ScrollArea::vertical()
                .id_salt("contour-vertices")
                .max_height(210.)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (idx, node) in nodes.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.weak(format!("#{}", idx + 1));
                            ui.add(
                                egui::DragValue::new(&mut node.x)
                                    .range(-500.0..=500.)
                                    .speed(0.3)
                                    .prefix("X:"),
                            );
                            ui.add(
                                egui::DragValue::new(&mut node.y)
                                    .range(-500.0..=500.)
                                    .speed(0.3)
                                    .prefix("Y:"),
                            );
                            reset_drag(ui, "Arc", &mut node.bulge, 0.0, |d| {
                                d.range(-0.95..=0.95).speed(0.01)
                            });
                            if len > 2
                                && ui
                                    .small_button("×")
                                    .on_hover_text("Remove vertex")
                                    .clicked()
                            {
                                remove_idx = Some(idx);
                            }
                        });
                    }
                });
            if let Some(i) = remove_idx {
                nodes.remove(i);
            }
            if nodes.len() < 64 && ui.button("+ Add vertex").clicked() {
                let last = nodes.last().cloned().unwrap_or(ContourNode {
                    x: 10.,
                    y: 0.,
                    bulge: 0.,
                });
                let first = nodes.first().cloned().unwrap_or_else(|| last.clone());
                nodes.push(ContourNode {
                    x: 0.5 * (last.x + first.x),
                    y: 0.5 * (last.y + first.y),
                    bulge: 0.,
                });
            }
        }
        CustomGlass::Inequality {
            lower,
            upper,
            x_min,
            x_max,
        } => {
            ui.weak("Supports x, pi, tau, e, ^, sin/cos/tan/sqrt/abs/exp/ln/min/max/clamp");
            ui.horizontal(|ui| {
                ui.label("f(x) < y:");
                ui.text_edit_singleline(lower);
            });
            if let Err(err) = parse_expr(lower) {
                ui.colored_label(ui.visuals().warn_fg_color, format!("f(x): {err}"));
            }
            ui.horizontal(|ui| {
                ui.label("y < g(x):");
                ui.text_edit_singleline(upper);
            });
            if let Err(err) = parse_expr(upper) {
                ui.colored_label(ui.visuals().warn_fg_color, format!("g(x): {err}"));
            }
            ui.horizontal(|ui| {
                ui.label("X bounds:");
                ui.add(egui::DragValue::new(x_min).range(-500.0..=499.5).speed(0.5));
                ui.label("..");
                ui.add(
                    egui::DragValue::new(x_max)
                        .range((*x_min + 0.5)..=500.)
                        .speed(0.5),
                );
            });
        }
    }
}

fn material(ui: &mut Ui, p: &mut Part, defaults: &Part, nm: f64, enable_rgb: &mut bool) {
    if p.supports_crystal() && p.crystal_controls(ui, nm) {
        return;
    }
    if p.lens.is_none() {
        choose_glass(ui, p, nm);
    }
    if p.lens.is_none() && p.spectra.bulk[0].is_none() {
        ui.horizontal_wrapped(|ui| {
            for (name, n, abbe) in [
                ("Water", 1.333, 55.8),
                ("Acrylic", 1.491, 57.),
                ("Polycarbonate", 1.586, 30.),
            ] {
                if ui
                    .small_button(name)
                    .on_hover_text(
                        "Approximate visible-range Cauchy model. Adjust n and Abbe below.",
                    )
                    .clicked()
                {
                    p.glass = catalog::CUSTOM;
                    p.light.nd = n;
                    p.light.abbe = abbe;
                    p.index_offset = 0.;
                }
            }
        });
    }
    if p.spectra.bulk[0].is_none() && p.glass == catalog::CUSTOM {
        reset_field(
            ui,
            "Index at d",
            &mut p.light.nd,
            defaults.light.nd,
            1.0..=3.,
            "",
            0.0001,
        );
        reset_field(
            ui,
            "Abbe number",
            &mut p.light.abbe,
            defaults.light.abbe,
            5.0..=150.,
            "",
            0.1,
        );
    } else if p.spectra.bulk[0].is_none() && p.glass == catalog::AGED {
        ui.weak("Illustrative yellowing and dispersion. Adjust transmission for age.");
    }
    // Re-evaluate after editing n or Abbe, including when the previous
    // offset is no longer valid for this glass.
    let low = p.min_index_offset();
    reset_field(
        ui,
        "Index offset",
        &mut p.index_offset,
        0.,
        low..=0.1,
        "",
        0.0001,
    );
    p.index_offset = p.index_offset.max(low);
    value(
        ui,
        &format!("Index · {nm:.0} nm"),
        format!("{:.5}", p.ior(nm)),
    );
    tint(
        ui,
        p,
        defaults.light.tint,
        "Transmission per 10 mm",
        spectrum::SpectrumRole::Transmission,
        enable_rgb,
    );
}
const AGED_TINT: [u8; 3] = [250, 199, 95];
const GEL_PRESETS: &[(&str, [u8; 3])] = &[
    ("Clear", [255, 255, 255]),
    ("Warm", [255, 175, 72]),
    ("Cool", [95, 185, 255]),
    ("Red", [255, 40, 40]),
    ("Green", [40, 220, 90]),
    ("Blue", [50, 120, 255]),
    ("Cyan", [0, 230, 240]),
    ("Aged", AGED_TINT),
];

fn tint(
    ui: &mut Ui,
    p: &mut Part,
    default_tint: [u8; 3],
    label: &str,
    role: spectrum::SpectrumRole,
    enable_rgb: &mut bool,
) {
    let default_open = p.light.spectral
        || p.light.tint != default_tint
        || matches!(p.kind, Source | Filter | Dichroic);
    let summary = if p.light.spectral {
        "Spectrum"
    } else if p.light.tint == default_tint {
        "Clear / default"
    } else {
        "Tinted"
    };
    section(
        ui,
        ("tint", label),
        label,
        summary,
        p.light.spectral || p.light.tint != default_tint,
        default_open,
        |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(!p.light.spectral, "Simple color")
                    .clicked()
                {
                    p.light.spectral = false;
                }
                if ui
                    .selectable_label(p.light.spectral, "Spectrum")
                    .on_hover_text(
                        "Edit full 380–780 nm emission/absorption curve with human cone curves",
                    )
                    .clicked()
                    && !p.light.spectral
                {
                    enable_spectrum(p);
                    *enable_rgb = true;
                }
            });
            if p.light.spectral {
                p.light.spd.editor(ui, role);
                return;
            }
            edit_tint(ui, "Tint", &mut p.light.tint, default_tint);
            if p.light.curve != imaging::Curve::default() {
                ui.colored_label(
                    crate::tools::science::accent(ui),
                    "Legacy 9-band spectrum curve active",
                )
                .on_hover_text("Edited in Full-Field Spectrum drawer");
            }
            tint_swatches(ui, &mut p.light.tint);
        },
    );
}

fn edit_tint(ui: &mut Ui, label: &str, rgb: &mut [u8; 3], default: [u8; 3]) {
    ui.push_id(label, |ui| {
        ui.horizontal(|ui| {
            ui.strong(label);
            let [r, g, b] = *rgb;
            let (rect, _) = ui.allocate_exact_size(vec2(56., 20.), Sense::hover());
            ui.painter()
                .rect_filled(rect, 3., Color32::from_rgb(r, g, b));
            ui.weak("OKLCH");
            if ui
                .add_enabled(*rgb != default, egui::Button::new("Reset"))
                .clicked()
            {
                *rgb = default;
            }
        });
        crate::tools::art::oklch_picker(ui, rgb);
    });
}
fn optical_controls(
    ui: &mut Ui,
    p: &mut Part,
    defaults: &Part,
    measured: Option<&str>,
    enable_rgb: &mut bool,
) {
    match p.kind {
        Source => emitter(ui, p, defaults, measured, enable_rgb),
        Plate => reset_field(
            ui,
            "Exposure",
            &mut p.light.power,
            defaults.light.power,
            0.0..=16.,
            "×",
            0.02,
        ),
        Dichroic => tint(
            ui,
            p,
            defaults.light.tint,
            "Transmission",
            spectrum::SpectrumRole::Transmission,
            enable_rgb,
        ),
        Filter => {
            ui.checkbox(&mut p.filter_grad, "Graduated (top → bottom)");
            ui.horizontal_wrapped(|ui| {
                for (label, ta, da, tb, db, grad) in [
                    (
                        "Grad ND 3-stop",
                        [255, 255, 255],
                        1.0,
                        [255, 255, 255],
                        0.125,
                        true,
                    ),
                    (
                        "Warm → Cool",
                        [255, 165, 60],
                        0.95,
                        [80, 175, 255],
                        0.95,
                        true,
                    ),
                    (
                        "Cyan → Magenta",
                        [0, 230, 240],
                        0.95,
                        [240, 60, 200],
                        0.95,
                        true,
                    ),
                ] {
                    let active = !p.light.spectral
                        && p.filter_grad == grad
                        && p.light.tint == ta
                        && p.filter_tint_b == tb
                        && (p.filter_density_a - da).abs() < 0.01
                        && (p.filter_density_b - db).abs() < 0.01;
                    if ui.selectable_label(active, label).clicked() {
                        p.light.spectral = false;
                        p.filter_grad = grad;
                        p.light.tint = ta;
                        p.filter_density_a = da;
                        p.filter_tint_b = tb;
                        p.filter_density_b = db;
                    }
                }
            });
            tint(
                ui,
                p,
                defaults.light.tint,
                if p.filter_grad {
                    "Top tint"
                } else {
                    "Transmission"
                },
                spectrum::SpectrumRole::Transmission,
                enable_rgb,
            );
            reset_slider(
                ui,
                &mut p.filter_density_a,
                defaults.filter_density_a,
                0.0..=1.,
                if p.filter_grad {
                    "Top density"
                } else {
                    "Neutral density"
                },
            );
            if p.filter_grad {
                ui.separator();
                edit_tint(
                    ui,
                    "Bottom tint",
                    &mut p.filter_tint_b,
                    defaults.filter_tint_b,
                );
                reset_slider(
                    ui,
                    &mut p.filter_density_b,
                    defaults.filter_density_b,
                    0.0..=1.,
                    "Bottom density",
                );
            }
        }
        Slide => {
            ui.checkbox(&mut p.negative, "Negative");
            ui.weak("Light passing through samples the photo. Use a parallel beam for a sharp contact print.");
        }
        Splitter => {
            reset_slider(
                ui,
                &mut p.light.split,
                defaults.light.split,
                0.0..=1.,
                "Reflected",
            );
        }
        CopyBeam => {
            ui.weak("Active · full power passes straight through and a second beam reflects.");
        }
        Depolarizer => {
            ui.weak("Removes polarization while preserving intensity.");
        }
        Blocker => {
            ui.weak("Opaque physical beam stop. Blocks every ray within its half-height.");
        }
        Retroreflector => {
            ui.weak(
                "90° orthogonal corner reflector returns incoming beams parallel to the source.",
            );
        }
        SlitMask => {
            ui.horizontal_wrapped(|ui| {
                for (label, count, duty, invert) in [
                    ("Single slit", 1, 0.35, false),
                    ("Double slit", 2, 0.30, false),
                    ("5-bar gobo", 5, 0.45, false),
                    ("Ronchi 16", 16, 0.50, false),
                ] {
                    let active = p.slit_count == count
                        && (p.slit_duty - duty).abs() < 0.01
                        && p.slit_invert == invert;
                    if ui.selectable_label(active, label).clicked() {
                        p.slit_count = count;
                        p.slit_duty = duty;
                        p.slit_invert = invert;
                    }
                }
            });
            reset_slider(
                ui,
                &mut p.slit_count,
                defaults.slit_count,
                1..=24,
                "Slit count",
            );
            reset_slider(
                ui,
                &mut p.slit_duty,
                defaults.slit_duty,
                0.05..=0.95,
                "Open duty",
            );
            ui.checkbox(&mut p.slit_invert, "Invert (opaque stripes)");
        }
        Grating => {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut p.grating_reflective, false, "Transmission");
                ui.selectable_value(&mut p.grating_reflective, true, "Reflection");
            });
            reset_field(
                ui,
                "Lines/mm",
                &mut p.grating_lines,
                defaults.grating_lines,
                50.0..=2400.,
                " /mm",
                5.,
            );
            ui.horizontal(|ui| {
                ui.label("Max order");
                for k in 0..=3_u8 {
                    let label = if k == 0 {
                        "0".to_owned()
                    } else {
                        format!("±{k}")
                    };
                    if ui.selectable_label(p.grating_orders == k, label).clicked() {
                        p.grating_orders = k;
                    }
                }
            });
            ui.weak(format!(
                "Grating pitch d = {:.3} µm",
                1000.0 / p.grating_lines.max(1.)
            ));
        }
        Diffuser => {
            p.finish.scattering_controls(ui);
            if p.finish.distribution == super::material::Distribution::Fan {
                ui.horizontal_wrapped(|ui| {
                    for (label, spread, trans) in [
                        ("Mist 8°", 8., 0.92),
                        ("Frosted 25°", 25., 0.85),
                        ("Softbox 65°", 65., 0.72),
                    ] {
                        if ui
                            .selectable_label((p.diffuser_spread - spread).abs() < 0.1, label)
                            .clicked()
                        {
                            p.diffuser_spread = spread;
                            p.diffuser_transmission = trans;
                        }
                    }
                });
                reset_field(
                    ui,
                    "Scatter spread ±",
                    &mut p.diffuser_spread,
                    defaults.diffuser_spread,
                    1.0..=85.,
                    "°",
                    0.5,
                );
            }
            reset_slider(
                ui,
                &mut p.diffuser_transmission,
                defaults.diffuser_transmission,
                0.05..=1.,
                "Transmission",
            );
            reset_slider(
                ui,
                &mut p.diffuser_rays,
                defaults.diffuser_rays,
                3..=9,
                "Scattered rays",
            );
        }
        PolarSplit | Retarder | Polarizer | Rotator => polarization(ui, p, defaults),
        _ => {}
    }
}
fn emitter(
    ui: &mut Ui,
    p: &mut Part,
    defaults: &Part,
    measured: Option<&str>,
    enable_rgb: &mut bool,
) {
    if p.emission == Emission::Photo {
        reset_field(
            ui,
            "Emission cone ±",
            &mut p.half_angle,
            defaults.half_angle,
            1.0..=75.,
            "°",
            0.1,
        );
        ui.checkbox(&mut p.negative, "Negative");
    }
    reset_field(
        ui,
        "Brightness",
        &mut p.light.power,
        defaults.light.power,
        0.0..=16.,
        "×",
        0.02,
    );
    ui.separator();
    if p.emission == Emission::Photo {
        reset_field(
            ui,
            "Angular exponent",
            &mut p.light.cosine_power,
            0.,
            0.0..=256.,
            "",
            0.1,
        );
        ui.weak("Relative radiance cos(θ)^m inside the cone. Zero keeps uniform radiance. A photo supplies one view.");
    }
    if let Some(name) = measured
        && p.emission == Emission::Photo
    {
        ui.strong(name);
        ui.weak("Per-pixel Stokes source. The bench transports it along each emitted direction.");
        tint(
            ui,
            p,
            defaults.light.tint,
            "Source color",
            spectrum::SpectrumRole::Emission,
            enable_rgb,
        );
        return;
    }
    ui.strong("Emitted polarization");
    ui.collapsing("Edit on the Poincaré sphere", |ui| {
        let state = light::Stokes::emit(p, 0., 550.);
        super::polarization::graphics(ui, state, Some(&mut p.light));
        ui.weak("Drag the disk for +V. Shift-drag for −V.");
    });
    reset_slider(
        ui,
        &mut p.light.degree,
        defaults.light.degree,
        0.0..=1.,
        "Degree",
    );
    if p.light.degree > 0. {
        if p.emission == Emission::Photo {
            ui.checkbox(&mut p.light.highlights,"Weight by brightness").on_hover_text("Simulate polarized highlights using photo luminance. Shadows stay less polarized.");
        }
        polarization(ui, p, defaults);
        reset_field(
            ui,
            "Ellipticity",
            &mut p.light.ellipticity,
            defaults.light.ellipticity,
            -45.0..=45.,
            "°",
            0.25,
        );
        ui.weak("0° linear · ±45° circular. Axis sweep varies from center to edge.");
    }
    tint(
        ui,
        p,
        defaults.light.tint,
        "Source color",
        spectrum::SpectrumRole::Emission,
        enable_rgb,
    );
}
fn polarization(ui: &mut Ui, p: &mut Part, defaults: &Part) {
    let l = &mut p.light;
    let d = &defaults.light;
    let label = match p.kind {
        Retarder if l.stress.is_some() => "Load angle",
        Retarder => "Fast axis",
        Rotator => "Rotation",
        PolarSplit => "Pass axis",
        _ => "Axis",
    };
    reset_field(ui, label, &mut l.axis, d.axis, -180.0..=180., "°", 0.5);
    if p.kind == PolarSplit {
        ui.checkbox(&mut p.finish.project_splitter, "Pass axis fixed to plate");
        ui.weak(if p.finish.project_splitter {
            "Project the physical axis into each ray’s transverse plane, as for a polarizer."
        } else {
            "Pass angle measured from local S at each incidence. At normal incidence S follows bench Z."
        });
    }
    if p.kind == Polarizer {
        reset_field(
            ui,
            "Crossed leakage",
            &mut l.leakage,
            d.leakage,
            0.0..=1.,
            "",
            0.0001,
        );
    }
    if p.kind == Retarder {
        let mut stress = l.stress.is_some();
        if ui.checkbox(&mut stress, "Photoelastic stress").changed() {
            l.stress = stress.then(Default::default);
        }
        if let Some(plate) = &mut l.stress {
            stress::controls(ui, plate, &mut l.axis, p.half);
            return;
        }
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
            reset_field(
                ui,
                "Thickness",
                &mut l.thickness_um,
                d.thickness_um.max(0.01),
                0.01..=5000.,
                " µm",
                0.1,
            );
            reset_field(
                ui,
                "Δn",
                &mut l.birefringence,
                d.birefringence,
                -1.0..=1.,
                "",
                0.0001,
            );
            reset_field(ui, "Mean index", &mut l.nd, d.nd, 1.0..=3., "", 0.001);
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
            reset_field(
                ui,
                "Optical delay",
                &mut l.delay,
                d.delay,
                0.0..=10000.,
                "nm",
                1.,
            );
        }
        reset_field(
            ui,
            "Delay at edge ±",
            &mut l.gradient,
            d.gradient,
            -4000.0..=4000.,
            "nm",
            1.,
        );
        ui.weak("Delay = Δn × thickness. Wave fractions at 550 nm. View between polarizers to see color.");
    } else if p.kind != PolarSplit {
        reset_field(
            ui,
            "Axis sweep ±",
            &mut l.gradient,
            d.gradient,
            -180.0..=180.,
            "°",
            0.5,
        );
    }
}

pub(super) fn apply_glass_choice(p: &mut Part, before: usize) {
    if before != p.glass {
        if p.glass == catalog::CUSTOM {
            let prev = Part {
                glass: before,
                ..p.clone()
            };
            p.light.nd = prev.base_index(587.56);
            p.light.abbe = (p.light.nd - 1.) / (prev.base_index(486.1) - prev.base_index(656.3));
        } else if p.glass == catalog::AGED {
            p.light.tint = AGED_TINT;
        } else if before == catalog::AGED && p.light.tint == AGED_TINT {
            p.light.tint = [255; 3];
        }
    }
}

pub(super) fn choose_glass(ui: &mut Ui, p: &mut Part, nm: f64) {
    material::constants(ui, material::Medium::Dielectric, &mut p.spectra.bulk[0], nm);
    if p.spectra.bulk[0].is_some() {
        p.index_offset = p.index_offset.max(p.min_index_offset());
        return;
    }
    let before = p.glass;
    let name = if p.lens.is_some() { "Glass 1" } else { "Glass" };
    catalog::select(ui, &mut p.glass, true, name);
    apply_glass_choice(p, before);
    p.index_offset = p.index_offset.max(p.min_index_offset());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_glass_preserves_offset_once() {
        let mut p = Part::new(Thick, 100.);
        p.index_offset = 0.05;
        let index = p.ior(587.56);
        let before = p.glass;
        p.glass = catalog::CUSTOM;
        apply_glass_choice(&mut p, before);
        assert!((p.ior(587.56) - index).abs() < 1e-10);
        assert_eq!(p.index_offset, 0.05);
    }

    #[test]
    fn editing_custom_glass_keeps_one_accessible_material_editor_and_reloadable_layout() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut b = Bench::default();
        let mut part = Part::new(Thick, 160.);
        part.glass = catalog::CUSTOM;
        part.light.nd = 1.05;
        part.light.abbe = 50.;
        part.index_offset = -0.1;
        b.project.scene[1] = part;
        let mut h = Harness::builder()
            .with_size(vec2(380., 2500.))
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .build_ui_state(|ui, b: &mut Bench| b.inspector(ui), b);
        h.run_steps(3);
        h.get_by_label("Water");
        h.get_by_label("Selected component");
        let p = &h.state().project;
        assert!(p.scene[1].ior(780.) >= 1.);
        let bytes = serde_json::to_vec_pretty(p).unwrap();
        let loaded = Project::decode(&bytes).unwrap();
        assert_eq!(loaded.scene[1].index_offset, p.scene[1].index_offset);
    }

    #[test]
    fn glass_choice_preserves_custom_tint_and_toggles_aged_preset() {
        let mut p = Part::new(Thick, 100.);
        p.light.tint = [120, 200, 255];

        let before = p.glass;
        p.glass = 1;
        apply_glass_choice(&mut p, before);
        assert_eq!(
            p.light.tint,
            [120, 200, 255],
            "standard glass switch preserves user tint"
        );

        let before = p.glass;
        p.glass = catalog::AGED;
        apply_glass_choice(&mut p, before);
        assert_eq!(p.light.tint, AGED_TINT);

        let before = p.glass;
        p.glass = 0;
        apply_glass_choice(&mut p, before);
        assert_eq!(
            p.light.tint,
            [255, 255, 255],
            "leaving aged glass clears the untouched aged preset tint"
        );
    }
}

#[cfg(test)]
mod film_controls_tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn apply_all_in_section_mode_includes_gradient_glass_and_skips_crystals() {
        let mut b = Bench::default();
        b.project.scene[1] = Part::new(Slab, 80.);
        b.project.scene.push(Part::new(Grin, 140.));
        let mut calcite = Part::new(Slab, 200.);
        calcite.crystal = Some(Default::default());
        b.project.scene.push(calcite);
        assert!(!b.project.imaging.active);
        let mut h = Harness::builder()
            .with_size(vec2(480., 760.))
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .build_ui_state(|ui, b: &mut Bench| b.coating_controls(ui, 550.), b);
        h.get_by_label("Thin films").click();
        h.run_steps(16);
        h.get_by_label("MgF₂").click();
        h.run_steps(3);
        h.get_by_label("Apply to all glass").click();
        h.run_steps(2);
        let scene = &h.state().project.scene;
        assert_ne!(scene[1].film, imaging::Stack::default());
        assert_eq!(scene[1].film, scene[3].film);
        assert_eq!(scene[4].film, imaging::Stack::default());
    }
}
