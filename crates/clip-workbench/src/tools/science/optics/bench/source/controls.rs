use super::{
    super::{light::Settings, polarization},
    model::{Direction, Groups, Paint, Polarization, Surface},
    *,
};
use clip_optics::mask::paint::Shape;
use egui::{DragValue, Slider};

fn direction(ui: &mut Ui, d: &mut Direction) {
    ui.add(
        Slider::new(&mut d.tilt, 0.0..=89.9)
            .text("From normal")
            .suffix("°"),
    );
    ui.add(
        Slider::new(&mut d.azimuth, -180.0..=180.)
            .text("Azimuth")
            .suffix("°"),
    );
}

fn state(ui: &mut Ui, st: &mut Polarization) {
    ui.add(Slider::new(&mut st.degree, 0.0..=1.).text("Degree"));
    ui.add(
        Slider::new(&mut st.axis, -90.0..=90.)
            .text("Axis")
            .suffix("°"),
    );
    ui.add(
        Slider::new(&mut st.ellipticity, -45.0..=45.)
            .text("Ellipticity")
            .suffix("°"),
    );
    let mut settings = Settings {
        degree: st.degree,
        axis: st.axis,
        ellipticity: st.ellipticity,
        ..Default::default()
    };
    polarization::graphics(ui, st.stokes(), Some(&mut settings));
    *st = Polarization {
        degree: settings.degree,
        axis: settings.axis,
        ellipticity: settings.ellipticity,
    };
}

fn surface(ui: &mut Ui, m: &mut Surface) {
    ui.horizontal_wrapped(|ui| {
        for (n, label) in [(1.333, "Water"), (1.49, "Acrylic"), (1.52, "Glass")] {
            if ui.small_button(label).clicked() {
                *m = Surface {
                    n,
                    ..Default::default()
                };
            }
        }
        if ui.small_button("Metal").clicked() {
            *m = Surface::metal();
        }
    });
    m.finish.controls(ui, true, false);
    m.finish.bands(ui);
    if !m.finish.metal {
        ui.add(
            Slider::new(&mut m.n, 1.0..=4.)
                .text("Index n")
                .fixed_decimals(3),
        );
        ui.add(Slider::new(&mut m.transmission, 0.0..=1.).text("Backlight share"));
        ui.add(Slider::new(&mut m.diffuse, 0.0..=1.).text("Diffuse albedo"));
        ui.horizontal(|ui| {
            ui.label("Body color");
            ui.color_edit_button_srgb(&mut m.albedo);
        });
    }
}

impl Editor {
    fn paint_controls(&mut self, ui: &mut Ui, d: &mut Design) {
        let count_summary = format!("{} strokes", d.marks.len());
        super::super::section(
            ui,
            "source-paint",
            "Paint on the image",
            &count_summary,
            !d.marks.is_empty(),
            true,
            |ui| {
                let b = &mut self.brush;
                if d.mode == Mode::Painted && !matches!(b.paint, Paint::State(_) | Paint::Restore) {
                    b.paint = Paint::State(b.saved_state);
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(matches!(b.paint, Paint::State(_)), "Polarization")
                        .clicked()
                    {
                        b.paint = Paint::State(b.saved_state);
                        self.guide = None;
                        self.view = View::Analyzer;
                    }
                    if d.mode != Mode::Painted {
                        if ui
                            .selectable_label(matches!(b.paint, Paint::Normal(_)), "Normal")
                            .clicked()
                        {
                            b.paint = Paint::Normal(b.saved_direction);
                            self.guide = Some(Guide::Normal);
                        }
                        for (layer, title) in [(false, "Material A"), (true, "Material B")] {
                            if ui
                                .selectable_label(b.paint == Paint::Material(layer), title)
                                .clicked()
                            {
                                b.paint = Paint::Material(layer);
                                self.selected = usize::from(layer);
                                self.guide = Some(Guide::Material);
                            }
                        }
                    }
                    ui.selectable_value(&mut b.paint, Paint::Restore, "Restore");
                });
                ui.horizontal_wrapped(|ui| {
                    for (shape, name) in [
                        (Shape::Brush, "Brush"),
                        (Shape::Line, "Line"),
                        (Shape::Disk, "Disk"),
                        (Shape::Rectangle, "Box"),
                    ] {
                        ui.selectable_value(&mut b.shape, shape, name);
                    }
                });
                ui.add(
                    Slider::new(&mut b.width, 0.002..=0.5)
                        .logarithmic(true)
                        .text("Brush radius")
                        .custom_formatter(|v, _| format!("{:.2} mm", v * d.height_mm)),
                );
                ui.add(Slider::new(&mut b.softness, 0.0..=1.).text("Feather"));
                ui.add(Slider::new(&mut b.opacity, 0.0..=1.).text("Amount"));
                match &mut b.paint {
                    Paint::State(p) => {
                        state(ui, p);
                        b.saved_state = *p;
                    }
                    Paint::Normal(dir) => {
                        direction(ui, dir);
                        b.saved_direction = *dir;
                    }
                    Paint::Restore => {
                        ui.weak("Restore the underlying state, mask and normal.");
                    }
                    Paint::Material(_) => {
                        ui.weak(
                            "Black selects A, white selects B. Gray mixes the two contributions.",
                        );
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(!d.marks.is_empty(), egui::Button::new("Clear strokes"))
                        .clicked()
                    {
                        d.marks.clear();
                        b.active = None;
                    }
                    ui.weak(format!("{} strokes", d.marks.len()));
                });
                if d.marks.len() >= model::MAX_MARKS || d.point_count() >= model::MAX_POINTS {
                    ui.weak("Drawing budget reached. Undo a stroke or export this map.");
                }
            },
        );
    }

    fn geometry(
        &mut self,
        ui: &mut Ui,
        d: &mut Design,
        photo: &ImageInput,
        item: Option<&crate::ClipItem>,
    ) {
        let label = match d.relief {
            Relief::Plane => "Plane",
            Relief::Luminance => "Luma relief",
            Relief::Depth => "Depth map",
            Relief::Normals => "RGB normals",
            Relief::Neural => "Estimated depth",
        };
        super::super::section(
            ui,
            "source-normals",
            "Surface normals",
            label,
            d.relief != Relief::Plane,
            true,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (model, label) in [
                        (Relief::Plane, "Plane"),
                        (Relief::Luminance, "Luma relief"),
                        (Relief::Depth, "Depth map"),
                        (Relief::Normals, "RGB normals"),
                        (Relief::Neural, "Estimated depth"),
                    ] {
                        if ui.selectable_value(&mut d.relief, model, label).changed() {
                            self.drop = if matches!(model, Relief::Depth | Relief::Normals) {
                                Drop::Relief
                            } else {
                                Drop::Photo
                            };
                        }
                    }
                });
                match d.relief {
                    Relief::Plane => direction(ui, &mut d.normal),
                    Relief::Depth | Relief::Normals => {
                        ui.push_id("relief", |ui| self.relief.show(ui, item));
                        if d.relief == Relief::Normals {
                            ui.weak(
                                "RGB encodes XYZ from −1 to +1. Green points up. Blue faces the camera.",
                            );
                        } else {
                            ui.weak(
                                "White is nearer the camera. Maps stretch to the source extent.",
                            );
                        }
                    }
                    Relief::Neural => {
                        if ui
                            .add_enabled(
                                !self.processing && photo.art.is_some(),
                                egui::Button::new("Estimate depth"),
                            )
                            .on_hover_text(
                                "Runs Depth Anything V3 locally. Downloads model weights on first use.",
                            )
                            .clicked()
                        {
                            self.infer = Default::default();
                            self.infer_key = photo.art.as_ref().map(|a| a.original.id());
                            self.infer_error = None;
                            self.pipeline.error = None;
                        }
                        ui.weak(
                            "Relative depth from Depth Anything V3. First use may download model weights.",
                        );
                        if self.processing {
                            ui.spinner();
                            if ui.small_button("Cancel inference").clicked() {
                                self.infer_key = None;
                                self.infer = Default::default();
                            }
                        }
                        if let Some(e) = &self.infer_error {
                            ui.colored_label(ui.visuals().warn_fg_color, e);
                        }
                    }
                    Relief::Luminance => {
                        ui.weak(
                            "Bright areas act as raised relief. This is an artistic depth assumption.",
                        );
                    }
                }
                if !matches!(d.relief, Relief::Plane | Relief::Normals) {
                    ui.add(Slider::new(&mut d.slope, -1.0..=1.).text("Height scale"));
                    ui.add(
                        Slider::new(&mut d.smoothing, 0.0..=0.1)
                            .text("Normal spacing")
                            .fixed_decimals(3),
                    );
                }
            },
        );
    }

    fn groups(&mut self, ui: &mut Ui, d: &mut Design, item: Option<&crate::ClipItem>) {
        let label = match d.groups {
            Groups::Uniform => {
                if d.invert {
                    "Uniform B"
                } else {
                    "Uniform A"
                }
            }
            Groups::Brightness => "Brightness",
            Groups::Color => "By color",
            Groups::Mask => "Mask file",
        };
        super::super::section(
            ui,
            "source-groups",
            "Material segmentation",
            label,
            d.groups != Groups::Uniform || d.invert,
            true,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (group, label) in [
                        (Groups::Uniform, "Uniform A"),
                        (Groups::Brightness, "Brightness"),
                        (Groups::Color, "By color"),
                        (Groups::Mask, "Mask file"),
                    ] {
                        if ui.selectable_value(&mut d.groups, group, label).changed() {
                            self.guide = Some(Guide::Material);
                            self.picking = false;
                            if group == Groups::Mask {
                                self.drop = Drop::Mask;
                            }
                        }
                    }
                });
                match d.groups {
                    Groups::Mask => {
                        ui.push_id("material-group", |ui| self.groups.show(ui, item));
                    }
                    Groups::Color => {
                        ui.horizontal_wrapped(|ui| {
                            ui.color_edit_button_srgb(&mut d.seed);
                            if ui
                                .toggle_value(&mut self.picking, "Pick in photo")
                                .clicked()
                            {
                                self.guide = None;
                                self.view = View::Total;
                            }
                        });
                        ui.add(Slider::new(&mut d.threshold, 0.0..=1.).text("Color tolerance"));
                    }
                    Groups::Brightness => {
                        ui.add(Slider::new(&mut d.threshold, 0.0..=1.).text("Split at"));
                    }
                    Groups::Uniform => {}
                }
                ui.checkbox(
                    &mut d.invert,
                    if d.groups == Groups::Uniform {
                        "Use material B"
                    } else {
                        "Swap regions"
                    },
                );
            },
        );
    }

    pub(super) fn controls(
        &mut self,
        ui: &mut Ui,
        d: &mut Design,
        photo: &mut ImageInput,
        item: Option<&crate::ClipItem>,
    ) {
        ui.horizontal_wrapped(|ui| {
            for (mode, title) in [
                (Mode::Painted, "Painted"),
                (Mode::Estimated, "Estimated"),
                (Mode::Rendered, "Rendered"),
            ] {
                if ui.selectable_value(&mut d.mode, mode, title).changed() {
                    self.guide = None;
                    self.drop = Drop::Photo;
                    self.picking = false;
                    self.viewport.fit();
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            let l = ui.label("Source height");
            ui.add(
                DragValue::new(&mut d.height_mm)
                    .speed(0.1)
                    .range(0.001..=1000.)
                    .suffix(" mm"),
            )
            .labelled_by(l.id);
        });
        if d.mode == Mode::Rendered {
            ui.add(
                Slider::new(&mut d.width, 64..=4096)
                    .text("Image width")
                    .suffix(" px"),
            );
            ui.weak("Orthographic spheres, checkerboard and sky. No visibility bounces or cast shadows.");
        } else {
            ui.push_id("source-photo", |ui| photo.show(ui, item));
            if d.mode == Mode::Estimated {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Drop into");
                    ui.selectable_value(&mut self.drop, Drop::Photo, "Photo");
                    ui.selectable_value(&mut self.drop, Drop::Relief, "Relief");
                    ui.selectable_value(&mut self.drop, Drop::Mask, "Mask");
                });
            }
        }
        if d.mode == Mode::Painted {
            ui.collapsing("Background polarization", |ui| state(ui, &mut d.background));
        }
        if d.mode == Mode::Estimated {
            ui.weak("Assumed single view. RGB intensity is retained. Surface and body fractions, normals and polarization are estimates.");
            self.geometry(ui, d, photo, item);
            self.groups(ui, d, item);
        }
        if d.mode != Mode::Painted {
            super::super::section(
                ui,
                "source-lighting",
                "Light and environment",
                &format!("Lamp {:.1}", d.lamp),
                false,
                false,
                |ui| {
                    direction(ui, &mut d.illumination);
                    ui.add(
                        Slider::new(&mut d.lamp, 0.0..=32.)
                            .logarithmic(true)
                            .text("Lamp"),
                    );
                    ui.add(
                        Slider::new(&mut d.ambient, 0.0..=32.)
                            .logarithmic(true)
                            .text("Environment"),
                    );
                    if d.mode == Mode::Estimated {
                        ui.add(Slider::new(&mut d.highlights, 0.0..=1.).text("Highlight prior"));
                    }
                },
            );
            super::super::section(
                ui,
                "source-materials",
                "Surface materials",
                if self.selected == 0 {
                    "Material A"
                } else {
                    "Material B"
                },
                false,
                false,
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut self.selected, 0, "Material A");
                        ui.selectable_value(&mut self.selected, 1, "Material B");
                    });
                    surface(ui, &mut d.surfaces[self.selected]);
                },
            );
        }
        self.paint_controls(ui, d);
        ui.weak("Layouts keep design settings and strokes. Supply external photos and maps when rebuilding. Export the Stokes map to keep the result.");
    }
}
