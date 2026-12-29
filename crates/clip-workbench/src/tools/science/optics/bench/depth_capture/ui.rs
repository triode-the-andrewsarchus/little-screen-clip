use super::*;

const EXPORT: &str = "photo-depth.tiff";

impl Studio {
    pub(super) fn controls(&mut self, ui: &mut Ui) {
        ui.weak("Move sideways and keep the same scene and zoom. Two additional views help check the depth.");
        let idle = !self.busy();
        let changed = ui
            .add_enabled_ui(idle, |ui| {
                self.add_views(ui);
                let edited = self.list_views(ui);
                let calibrated = !self.views.is_empty() && self.camera_controls(ui);
                let fill = !self.views.is_empty()
                    && ui
                        .checkbox(&mut self.fill, "Fill gaps from the reference photo")
                        .on_hover_text(
                            "Inference will be marked separately in the confidence preview.",
                        )
                        .changed();
                edited || calibrated || fill
            })
            .inner;
        if changed {
            self.result = None;
            self.job.error = None;
        }
        ui.add_space(10.);
        if idle {
            let title = if self.views.is_empty() {
                "Estimate from reference"
            } else {
                "Reconstruct depth"
            };
            if ui.button(title).clicked() {
                self.run(ui.ctx());
            }
        } else {
            self.job_status(ui);
        }
        for error in [
            &self.additions.error,
            &self.calibration_load.error,
            &self.job.error,
        ]
        .into_iter()
        .flatten()
        {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }

    fn add_views(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if let Some(reference) = &self.reference {
                ui.strong("Reference");
                ui.add(egui::Label::new(&reference.photo.name).truncate());
            }
        });
        if clip_studios::ui_ext::is_zenity_available() {
            if ui
                .add_enabled(
                    self.views.len() < backend::MAX_VIEWS,
                    egui::Button::new("Add depth views…"),
                )
                .clicked()
            {
                self.add(None);
            }
        } else {
            ui.add(
                egui::TextEdit::multiline(&mut self.paths)
                    .desired_rows(2)
                    .hint_text("One photo path per line"),
            );
            if ui
                .add_enabled(
                    !self.paths.trim().is_empty() && self.views.len() < backend::MAX_VIEWS,
                    egui::Button::new("Add views"),
                )
                .clicked()
            {
                let paths = self
                    .paths
                    .lines()
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .map(PathBuf::from)
                    .collect();
                self.add(Some(paths));
                self.paths.clear();
            }
        }
        if self.views.is_empty() {
            ui.weak("Drop a photo here or add views above.");
        }
    }

    fn list_views(&mut self, ui: &mut Ui) -> bool {
        let mut remove = None;
        for (i, view) in self.views.iter().enumerate() {
            ui.push_id(i, |ui| {
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.small_button("Remove").clicked() {
                        remove = Some(i);
                    }
                    ui.add(egui::Label::new(&view.name).truncate())
                        .on_hover_text(&view.name);
                });
                if let Some(status) = self.result.as_ref().and_then(|r| r.reports.get(i)) {
                    self.view_status(ui, status);
                }
            });
        }
        if let Some(i) = remove {
            self.views.remove(i);
            let id = i + 1;
            if self.baseline_view == id {
                self.baseline_mm = 0.;
                self.baseline_view = 1;
            } else if self.baseline_view > id {
                self.baseline_view -= 1;
            }
        }
        remove.is_some()
    }

    fn view_status(&self, ui: &mut Ui, status: &backend::Status) {
        if let Some(reason) = &status.message {
            ui.colored_label(ui.visuals().warn_fg_color, reason);
        } else {
            ui.weak(format!("{:.0}% depth coverage", 100. * status.coverage));
        }
        if let (Some(inliers), Some(matches), Some(angle)) =
            (status.inliers, status.matches, status.parallax)
        {
            ui.weak(format!(
                "{inliers} of {matches} matches · {angle:.1}° parallax"
            ));
        }
    }

    fn camera_controls(&mut self, ui: &mut Ui) -> bool {
        ui.collapsing("Camera calibration", |ui| {
            let mut changed = false;
            if self.calibration.is_none() {
                changed |= ui.add_enabled(self.views.len() == 1, egui::Checkbox::new(&mut self.rectified, "Already rectified stereo pair"))
                    .on_disabled_hover_text("Keep only the right-hand photo alongside the reference for a rectified pair.")
                    .on_hover_text("The reference is on the left. The right photo must have aligned scanlines.").changed();
                ui.horizontal(|ui| {
                    ui.label("35 mm equivalent");
                    changed |= ui.add(egui::DragValue::new(&mut self.focal).range(0. ..=2000.)
                        .suffix(" mm").custom_formatter(|v,_| {
                            if v==0. {"Auto".into()} else {format!("{v:.1} mm")}
                        })).on_hover_text("Auto uses available camera metadata. A 28 mm estimate is used when no focal length is recorded.").changed();
                });
            }
            changed |= self.scale_controls(ui);
            ui.horizontal_wrapped(|ui| {
                if clip_studios::ui_ext::is_zenity_available() && ui.button("Load calibration…").clicked() {
                    self.load_calibration(None);
                }
                if self.calibration.is_some() && ui.button("Clear calibration").clicked() {
                    self.calibration = None;
                    changed = true;
                }
            });
            if let Some(calibration) = &self.calibration {
                ui.weak(format!("Loaded {} cameras", calibration.views.len()));
            }
            changed
        }).body_returned.unwrap_or(false)
    }

    fn scale_controls(&mut self, ui: &mut Ui) -> bool {
        if self.calibration.as_ref().is_some_and(|c| c.poses_in_meters) {
            return false;
        }
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Measured camera move");
            changed |= ui
                .add(
                    egui::DragValue::new(&mut self.baseline_mm)
                        .range(0. ..=100_000.)
                        .speed(1.)
                        .suffix(" mm")
                        .custom_formatter(|v, _| {
                            if v == 0. {
                                "Relative scale".into()
                            } else {
                                format!("{v:.1} mm")
                            }
                        }),
                )
                .on_hover_text("Distance from the reference camera position to the selected view.")
                .changed();
        });
        if self.baseline_mm > 0. && self.views.len() > 1 {
            let label = self
                .views
                .get(self.baseline_view - 1)
                .map_or("Choose depth view", |v| &v.name);
            egui::ComboBox::from_id_salt("depth-baseline-view")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for (i, v) in self.views.iter().enumerate() {
                        changed |= ui
                            .selectable_value(&mut self.baseline_view, i + 1, &v.name)
                            .changed();
                    }
                });
        }
        changed
    }

    fn job_status(&mut self, ui: &mut Ui) {
        let stage = if self.job.busy() {
            self.progress
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone()
        } else if self.additions.busy() {
            "Opening depth views…".into()
        } else {
            "Opening camera calibration…".into()
        };
        ui.horizontal_wrapped(|ui| {
            ui.spinner();
            ui.label(stage);
            if ui.button("Cancel").clicked() {
                self.job = Import::default();
                self.additions = Import::default();
                self.calibration_load = Import::default();
            }
        });
    }

    pub(super) fn viewer(&mut self, ui: &mut Ui, save: &mut ToolExport) -> bool {
        let Some(reference) = &self.reference else {
            return false;
        };
        let Some(result) = &self.result else {
            picture(ui, &reference.picture);
            return false;
        };
        let can_apply = !self.busy() && result.field.measured() + result.inferred > 0;
        let mut apply = false;
        ui.horizontal_wrapped(|ui| {
            apply = ui
                .add_enabled(can_apply, egui::Button::new("Use depth on bench"))
                .clicked();
            ui.separator();
            for (mode, title) in [
                (View::Depth, "Depth"),
                (View::Confidence, "Confidence"),
                (View::Photo, "Reference"),
            ] {
                ui.selectable_value(&mut self.view, mode, title);
            }
            let field = result.field.clone();
            if can_apply {
                save.stream_export(ui, EXPORT, EXPORT, move |out, _| {
                    let [w, h] = field.size();
                    let rgb = image::Rgb32FImage::from_fn(w, h, |x, y| {
                        let [z, c] = field.pixels()[(y * w + x) as usize];
                        let origin = if z == 0. {
                            0.
                        } else if c > 0. {
                            1.
                        } else {
                            2.
                        };
                        image::Rgb([z, c, origin])
                    });
                    rgb.write_with_encoder(image::codecs::tiff::TiffEncoder::new(out))
                        .map_err(|e| e.to_string())
                });
            }
        });
        save.export_status(ui, &[EXPORT]);
        let [w, h] = result.field.size();
        let total = f64::from(w) * f64::from(h);
        ui.horizontal_wrapped(|ui| {
            let measured = 100. * result.field.measured() as f64 / total;
            let inferred = 100. * result.inferred as f64 / total;
            ui.weak(format!("{w} × {h} · {}", units(&result.field)));
            ui.label(format!("{measured:.0}% matched"))
                .on_hover_text("Teal shows geometric matching confidence.");
            ui.label(format!("{inferred:.0}% inferred"))
                .on_hover_text("Amber shows depth estimated from the reference alone.");
            ui.weak(format!(
                "{:.0}% unknown",
                (100. - measured - inferred).max(0.)
            ));
        });
        if let Some(note) = &result.note {
            ui.weak(note);
        }
        let shown = match self.view {
            View::Photo => &reference.picture,
            View::Depth => &result.depth,
            View::Confidence => &result.confidence,
        };
        let response = picture(ui, shown);
        if self.view != View::Photo
            && let Some(pos) = response.hover_pos()
        {
            let uv = (pos - response.rect.min) / response.rect.size();
            let x = ((uv.x * w as f32) as u32).min(w - 1);
            let y = ((uv.y * h as f32) as u32).min(h - 1);
            let [z, c] = result.field.pixels()[(y * w + x) as usize];
            let text = if z <= 0. {
                "Depth unknown".into()
            } else if c > 0. {
                format!(
                    "{z:.4} · {} · match confidence {:.0}%",
                    units(&result.field),
                    100. * c
                )
            } else {
                format!("{z:.4} · {} · inferred", units(&result.field))
            };
            response.on_hover_text(text);
        }
        apply
    }
}

fn units(field: &Map) -> &str {
    match field.units() {
        Units::Relative => "Relative depth",
        Units::Meters => "Meters",
    }
}

fn picture(ui: &mut Ui, pic: &TextureHandle) -> egui::Response {
    let max = ui.available_size().max(egui::vec2(8., 8.));
    let scale = (max / pic.resolution_vec2()).min_elem();
    ui.add(egui::Image::new(pic).fit_to_exact_size(pic.resolution_vec2() * scale))
}
