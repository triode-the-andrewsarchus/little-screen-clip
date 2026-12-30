use super::super::*;

impl ImagePreviewState {
    pub(crate) fn has_view_metadata(&self) -> bool {
        self.layer_inspector.has_document()
            || self.metadata.as_ref().is_some_and(|meta| {
                [
                    &meta.make,
                    &meta.model,
                    &meta.lens_model,
                    &meta.date_time,
                    &meta.exposure_time,
                    &meta.software,
                ]
                .iter()
                .any(|value| value.as_ref().is_some_and(|value| !value.trim().is_empty()))
                    || meta.iso.is_some()
                    || meta.f_number.is_some()
                    || meta.focal_length.is_some()
                    || meta.has_gps()
                    || meta.gps_altitude.is_some()
                    || !meta.groups.is_empty()
            })
    }

    pub(crate) fn render_view_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &AppPalette,
    ) {
        if !self.has_view_metadata() {
            return;
        }
        self.layer_inspector.ui(ui, ctx, palette);
        let Some(meta) = &self.metadata else {
            return;
        };
        let text = hex_to_c32(&palette.colors.text_secondary);
        let accent = hex_to_c32(&palette.harmonies.base);
        ui.label(egui::RichText::new("Metadata").strong().color(accent));
        let entries = [
            ("Make", meta.make.clone()),
            ("Camera", meta.model.clone()),
            ("Lens", meta.lens_model.clone()),
            ("Date / Time", meta.date_time.clone()),
            ("ISO", meta.iso.map(|value| value.to_string())),
            (
                "Aperture",
                meta.f_number.map(|value| format!("f/{value:.1}")),
            ),
            ("Exposure", meta.exposure_time.clone()),
            (
                "Focal Length",
                meta.focal_length.map(|value| format!("{value:.1} mm")),
            ),
            ("Software", meta.software.clone()),
            (
                "GPS Altitude",
                meta.gps_altitude.map(|value| format!("{value:.1} m")),
            ),
        ];
        if ui.available_width() >= 210.0 {
            egui::Grid::new("image_exif_grid")
                .num_columns(2)
                .spacing([8.0, 4.0])
                .show(ui, |ui| {
                    for (label, value) in &entries {
                        if let Some(value) = value.as_deref().filter(|v| !v.trim().is_empty()) {
                            ui.label(egui::RichText::new(*label).strong().color(text));
                            ui.add(egui::Label::new(value).wrap());
                            ui.end_row();
                        }
                    }
                });
        } else {
            for (label, value) in &entries {
                if let Some(value) = value.as_deref().filter(|v| !v.trim().is_empty()) {
                    ui.label(egui::RichText::new(*label).strong().color(text));
                    ui.add(egui::Label::new(value).wrap());
                    ui.add_space(crate::ui_ext::SPACE_XS);
                }
            }
        }
        if let (Some(lat), Some(lon)) = (meta.gps_latitude, meta.gps_longitude) {
            ui.add_space(crate::ui_ext::SPACE_XS);
            ui.label(egui::RichText::new("GPS Coordinates").strong().color(text));
            ui.label(format!("{lat:.6}, {lon:.6}"));
            ui.horizontal(|ui| {
                let copy = clip_ui::buttons::ButtonRole::Secondary
                    .button_with_icon(Some(Icon::Copy), "Copy", palette)
                    .compact();
                if ui.add(copy).clicked() {
                    ctx.copy_text(format!("{lat:.6}, {lon:.6}"));
                }
                if let Some(osm) = meta.osm_url() {
                    let map = clip_ui::buttons::ButtonRole::Secondary
                        .button_with_icon(Some(Icon::Search), "Map", palette)
                        .compact();
                    if ui
                        .add(map)
                        .on_hover_text("Open GPS location in OpenStreetMap")
                        .clicked()
                    {
                        ctx.open_url(egui::output::OpenUrl::new_tab(osm));
                    }
                }
            });
        }
        for group in meta.groups.iter() {
            ui.separator();
            ui.add(
                egui::Label::new(egui::RichText::new(&group.title).strong().color(accent)).wrap(),
            );
            if group.fields.is_empty() {
                ui.label("No supported fields");
            }
            for (key, value) in &group.fields {
                ui.label(egui::RichText::new(*key).strong().color(text));
                ui.add(egui::Label::new(value).wrap().selectable(true));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendered_metadata_gps_copy_button_publishes_selected_coordinates() {
        let mut png_bytes = Vec::new();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([20, 40, 60, 255]))
            .write_to(
                &mut std::io::Cursor::new(&mut png_bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        let mut state = ImagePreviewState::from_bytes_with_meta(
            png_bytes,
            "image/png".into(),
            None,
            "Synthetic metadata fixture".into(),
            &AppConfig::default(),
        )
        .unwrap();
        state.metadata = Some(little_clip_ops::metadata::ImageMetadataSummary {
            make: Some("Synthetic Camera Co.".to_owned()),
            model: Some("Fixture 1".to_owned()),
            gps_latitude: Some(47.25),
            gps_longitude: Some(-122.5),
            groups: vec![little_clip_ops::metadata::MetadataGroup {
                title: "XMP sidecar · photo.NEF.xmp".into(),
                fields: vec![("Title", "Lakeside morning".into())],
            }]
            .into(),
            ..Default::default()
        });

        let ctx = egui::Context::default();
        crate::ui_ext::configure_workbench_style(&ctx);
        let palette = AppPalette::default();
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 800.0));
        let _ = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(screen_rect),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        state.render_view_toolbar(ui, ctx, &palette);
                    })
                });
            },
        );
        let initial = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(screen_rect),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        state.render_view_toolbar(ui, ctx, &palette);
                    })
                });
            },
        );
        for label in ["XMP sidecar · photo.NEF.xmp", "Lakeside morning"] {
            assert!(
                initial.shapes.iter().any(|shape| matches!(&shape.shape,
                    egui::Shape::Text(text) if text.galley.text() == label)),
                "missing {label}"
            );
        }
        let copy_position = initial
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text() == "Copy" => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| {
                let labels = initial
                    .shapes
                    .iter()
                    .filter_map(|clipped| match &clipped.shape {
                        egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                panic!("rendered GPS coordinate Copy action missing; labels={labels:?}")
            });
        let mut render = |events| {
            clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(screen_rect),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            state.render_view_toolbar(ui, ctx, &palette);
                        })
                    });
                },
            )
        };
        render(vec![egui::Event::PointerMoved(copy_position)]);
        render(vec![
            egui::Event::PointerMoved(copy_position),
            egui::Event::PointerButton {
                pos: copy_position,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        let copied = render(vec![
            egui::Event::PointerMoved(copy_position),
            egui::Event::PointerButton {
                pos: copy_position,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]);

        assert_eq!(
            clip_ui::test_support::copied_text(&copied.platform_output),
            "47.250000, -122.500000"
        );
    }
}
