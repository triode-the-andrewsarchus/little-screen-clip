//! Viewer controls and geographic feature details.

use super::super::{map_camera, radiation, solar};
use super::Viewer;
use little_clip_core::{
    geography::{
        Kind,
        basemap::{BasemapStyle, GlobeCamera, MAX_MAP_ZOOM, MIN_MAP_ZOOM, ProjectionMode},
    },
    palette::AppPalette,
};

fn projection_controls(
    ui: &mut egui::Ui,
    camera: &mut GlobeCamera,
    lighting: &mut bool,
    earth: bool,
) {
    for (label, mode) in [
        ("Auto 3D→2D", ProjectionMode::Auto),
        ("3D Globe", ProjectionMode::Globe3D),
        ("2D Map", ProjectionMode::Map2D),
    ] {
        if !earth && mode == ProjectionMode::Auto {
            continue;
        }
        let active = camera.mode == mode && (!earth || !camera.orbit.active());
        if ui.selectable_label(active, label).clicked() {
            camera.mode = mode;
            camera.orbit = Default::default();
        }
    }
    ui.checkbox(lighting, "Day and night").on_hover_text(
        "Show the sunlit and night sides at the selected time. Turn off to see the entire surface.",
    );
}

impl Viewer {
    pub(super) fn toolbar(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        show_zoom_controls: bool,
    ) {
        if let Some(center) = self.solar_system.as_ref().map(|view| view.center) {
            self.solar_toolbar(ui, palette, center);
        } else if self.moon_camera.is_some() {
            self.moon_toolbar(ui, palette);
        } else if self.world.is_some() {
            self.world_toolbar(ui, palette);
        } else {
            self.earth_toolbar(ui, palette, show_zoom_controls);
        }
    }

    fn moon_toolbar(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        let target = ui
            .horizontal_wrapped(|ui| {
                let camera = self.moon_camera.as_mut()?;
                use clip_ui::buttons::ButtonRole::Secondary;
                let earth = ui
                    .add(Secondary.button("Return to Earth", palette).compact())
                    .clicked();
                if ui
                    .add(Secondary.button("Reset Moon view", palette).compact())
                    .clicked()
                {
                    *camera = map_camera::lunar_camera();
                }
                ui.separator();
                ui.checkbox(&mut self.sky.visible, "Sky and planets");
                ui.checkbox(&mut self.sky.lighting, "Day and night");
                ui.separator();
                let orbit = ui
                    .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Moon orbit"))
                    .clicked();
                self.shared_sky_controls(ui, palette);
                Some((earth, orbit))
            })
            .inner;
        match target {
            Some((true, _)) => self.select_solar_target(solar::EARTH, ui.ctx()),
            Some((_, true)) => self.open_solar_system(solar::EARTH, ui.ctx()),
            _ => {
                ui.horizontal_wrapped(|ui| {
                    self.lunar_download(ui, palette);
                    self.body_assets(ui, palette);
                })
                .inner
            }
        }
    }

    pub(super) fn earth_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        show_zoom_controls: bool,
    ) {
        let terrain_available =
            self.downloader.status.has_gebco || self.downloader.status.local_hgt_count > 0;
        let active_layers = [
            self.show_country_borders,
            self.show_state_borders,
            self.labels.cities,
            self.labels.detailed,
            self.show_rivers,
            self.show_roads,
            self.show_contours && terrain_available,
            self.sky.visible && self.sky.assets.is_some(),
            self.sky.constellations,
        ]
        .into_iter()
        .filter(|&on| on)
        .count();

        ui.horizontal_wrapped(|ui| {
            projection_controls(ui,&mut self.camera,&mut self.sky.lighting,true);
            self.sky.magnetic.entry(solar::EARTH).or_default().controls(ui, solar::EARTH, &self.camera);
            ui.separator();
            for (label, style) in [
                ("Natural", BasemapStyle::Natural),
                ("Hypsometric", BasemapStyle::Hypsometric),
                ("Oilslick", BasemapStyle::Oilslick),
                ("Hillshade", BasemapStyle::Hillshade),
            ] {
                let enabled = style == BasemapStyle::Natural || terrain_available;
                let button = egui::Button::selectable(self.style == style, label);
                if ui
                    .add_enabled(enabled, button)
                    .on_disabled_hover_text(
                        "Load elevation data in Assets & Licenses to enable terrain shading.",
                    )
                    .clicked()
                {
                    self.style = style;
                }
            }
            ui.separator();
            ui.menu_button(format!("Layers ({active_layers})"), |ui| {
                clip_ui::ui_ext::section_header(ui, "Map Overlays", palette);
                ui.checkbox(&mut self.show_country_borders, "Countries")
                    .on_hover_text("Show country borders and coastline outlines.");
                ui.checkbox(&mut self.show_state_borders, "States");
                ui.checkbox(&mut self.show_rivers, "Rivers");
                ui.checkbox(&mut self.show_roads, "Roads");
                ui.add_enabled(
                    terrain_available,
                    egui::Checkbox::new(&mut self.show_contours, "Contours"),
                )
                .on_disabled_hover_text("Contours require GEBCO elevation or local HGT terrain.");

                clip_ui::ui_ext::section_header(ui, "Labels", palette);
                ui.checkbox(&mut self.labels.cities, "City names");
                ui.checkbox(&mut self.labels.detailed, "Detailed names").on_hover_text(
                    "Show neighborhood, road, rail, and ferry names at close zoom. Transportation names follow the Roads layer.",
                );

                clip_ui::ui_ext::section_header(ui, "Sky & Lighting", palette);
                self.earth_sky_options(ui);
                ui.checkbox(&mut self.sky.constellations, "Constellations").on_hover_text(
                    "Show Stellarium’s Modern figures. The star catalog is available in Assets & Licenses.",
                );
            });
            ui.separator();
            if ui
                .add(
                    clip_ui::buttons::ButtonRole::Secondary
                        .button("Globe", palette)
                        .compact(),
                )
                .clicked()
            {
                self.camera.zoom = 1.0;
                self.camera.orbit = Default::default();
            }
            if ui
                .add(
                    clip_ui::buttons::ButtonRole::Secondary
                        .button("Fit", palette)
                        .compact(),
                )
                .clicked()
            {
                self.fit_document();
            }
            clip_ui::buttons::toggle(ui, &mut self.show_assets_panel, "Assets & Licenses…");
            if show_zoom_controls {
                ui.separator();
                self.zoom_controls(ui, palette);
            }
        });
    }

    fn shared_sky_controls(&mut self, ui: &mut egui::Ui, _palette: &AppPalette) {
        ui.separator();
        ui.checkbox(&mut self.sky.constellations, "Constellations")
            .on_hover_text("Show Stellarium’s Modern figures. The star catalog is available in Assets & Licenses.");
        if let Some(system) = self
            .solar_system
            .as_mut()
            .filter(|system| system.center == solar::SUN)
        {
            system.small_body_overlays(ui);
            if let Some(date) = ui
                .menu_button("Comet flybys", |ui| system.flybys(ui))
                .inner
                .flatten()
            {
                self.timeline.jump_to(date);
            }
        }
        clip_ui::buttons::toggle(ui, &mut self.show_assets_panel, "Assets & Licenses…");
    }

    fn earth_sky_options(&mut self, ui: &mut egui::Ui) {
        if self.sky.assets.is_some() {
            ui.checkbox(&mut self.sky.visible, "Sky and planets");
            ui.add_enabled(
                    self.sky.visible,
                    egui::Checkbox::new(&mut self.sky.readable, "Larger sky objects"),
                )
                .on_hover_text("Enlarge the Sun and Moon up to 16×, with larger planet markers. Uses physical sizes during eclipses.");
        }
    }

    fn world_toolbar(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        let Some(body) = self.world.as_ref().map(|world| world.body) else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            let orbit = if body.kind() == solar::Kind::Moon {
                body.parent
                    .and_then(solar::body)
                    .map(|parent| (parent.id, format!("Orbit around {}", parent.name)))
            } else {
                solar::satellites(body.id)
                    .find(|_| body.id != solar::SUN)
                    .map(|_| (body.id, "Moon orbits".to_string()))
            };
            if let Some((center, title)) = orbit
                && ui
                    .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, title))
                    .clicked()
            {
                self.open_solar_system(center, ui.ctx());
                return;
            }
            ui.separator();
            if let Some(world) = self.world.as_mut().filter(|_| body.id != solar::SUN) {
                projection_controls(ui, &mut world.camera, &mut self.sky.lighting, false);
                self.sky
                    .magnetic
                    .entry(body.id)
                    .or_default()
                    .controls(ui, body.id, &world.camera);
                match body.id {
                    299 => {
                        let available = world.texture().is_some();
                        ui.separator();
                        ui.selectable_value(&mut world.venus_radar, false, "Clouds")
                            .on_hover_text(
                                "Modeled visible cloud tops · applies to both projections",
                            );
                        ui.add_enabled_ui(available, |ui| {
                            ui.selectable_value(&mut world.venus_radar, true, "Radar surface")
                                .on_hover_text("Colorized surface relief beneath the clouds");
                        })
                        .response
                        .on_disabled_hover_text("Download the Venus surface map first");
                    }
                    499 => world.mars.controls(ui),
                    199 | 501 | 502 | 602 => {
                        let description = match body.id {
                            199 => "Sodium emission and anti-solar tail",
                            501 => "Volcanic plumes and nightglow",
                            502 => "UV oxygen glow and a speculative intermittent plume",
                            _ => "South polar ice jets",
                        };
                        ui.weak("Enhanced FX").on_hover_text(format!(
                            "{description} · modeled in 3D with day and night enabled"
                        ));
                    }
                    _ => {}
                }
                ui.separator();
            }
            if self.planet_guide.is_none() {
                ui.strong(body.name);
                if let Some(radius) = body.radius {
                    ui.label(format!("{radius:.1} km mean radius"));
                }
            }
            self.shared_sky_controls(ui, palette);
            self.body_assets(ui, palette);
            if body.id == 499 && self.world.as_ref().is_some_and(|w| w.mars.needs_download()) {
                use crate::geography_downloader::DownloadPack;
                if self.downloader.active == Some(DownloadPack::MarsRelief) {
                    self.download_progress(ui, palette);
                } else if ui
                    .add_enabled(
                        self.downloader.active.is_none(),
                        egui::Button::new("Download MOLA · 2.16 GB"),
                    )
                    .clicked()
                {
                    self.downloader
                        .start(DownloadPack::MarsRelief, &self.config);
                }
            }
        });
    }

    pub(super) fn solar_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        center: solar::Id,
    ) {
        ui.horizontal_wrapped(|ui| {
            let earth_label = if self.trajectory.is_some() {
                "Earth"
            } else {
                "Back to map"
            };
            if ui
                .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, earth_label))
                .clicked()
            {
                if self.trajectory.is_some() {
                    self.select_solar_target(solar::EARTH, ui.ctx());
                } else {
                    self.return_to_map();
                    ui.ctx().request_repaint();
                }
            }
            if center == solar::SUN
                && let (Some(trajectory), Some(system)) = (&self.trajectory, &mut self.solar_system)
            {
                ui.separator();
                ui.strong(&trajectory.name).on_hover_ui(|ui| {
                    ui.label(trajectory.source_label());
                    ui.label("Sun-centered J2000 ecliptic");
                    ui.label("Linear interpolation between recorded positions");
                });
                if ui
                    .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Fit trajectory"))
                    .clicked()
                {
                    system.fit_trajectory();
                }
            }
            if let Some(body) = solar::body(center).filter(|body| body.id != solar::SUN) {
                ui.separator();
                ui.label(format!("{} moon orbits", body.name));
                egui::ComboBox::from_id_salt("solar-system-moons")
                    .selected_text("Moons")
                    .show_ui(ui, |ui| {
                        for moon in solar::satellites(center) {
                            if ui
                                .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, moon.name))
                                .clicked()
                            {
                                self.select_solar_target(moon.id, ui.ctx());
                                ui.close();
                            }
                        }
                    });
            }
            self.shared_sky_controls(ui, palette);
        });
    }

    pub(super) fn zoom_controls(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        let mut zoom_f32 = self.moon_camera.as_ref().unwrap_or(&self.camera).zoom as f32;
        ui.horizontal(|ui| {
            if ui
                .add(
                    clip_ui::buttons::ButtonRole::Secondary
                        .button("Fit map", palette)
                        .compact(),
                )
                .clicked()
            {
                self.fit_document();
                zoom_f32 = self.camera.zoom as f32;
            }
            let response = ui.add(
                egui::Slider::new(&mut zoom_f32, MIN_MAP_ZOOM as f32..=MAX_MAP_ZOOM as f32)
                    .logarithmic(true)
                    .show_value(false)
                    .text("Zoom"),
            );
            if clip_ui::sliders::slider_double_clicked(ui, &response) {
                self.fit_document();
            } else if response.changed() {
                self.moon_camera.as_mut().unwrap_or(&mut self.camera).zoom = zoom_f32 as f64;
            }
        });
    }

    fn layer_picker(&mut self, ui: &mut egui::Ui) {
        if self.document.layers.len() < 2 {
            return;
        }
        let mut selected = self.layer;
        let label = selected
            .map(|i| self.document.layers[i].0.as_str())
            .unwrap_or("All layers");
        egui::ComboBox::from_id_salt("geography-layer")
            .width(ui.available_width())
            .selected_text(label)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut selected, None, "All layers");
                for (i, (name, indices)) in self.document.layers.iter().enumerate() {
                    ui.selectable_value(
                        &mut selected,
                        Some(i),
                        format!("{name} · {}", indices.len()),
                    );
                }
            });
        if selected != self.layer {
            self.select_layer(selected)
        }
    }

    pub(super) fn details(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        if !self.document.title.is_empty() {
            ui.heading(&self.document.title);
        }
        ui.label(format!(
            "{} shapes · {} positions",
            self.document.features.len(),
            self.document.points
        ));
        self.zoom_controls(ui, palette);
        self.layer_picker(ui);
        let indices = self.layer_indices();
        let count = indices.map_or(self.document.features.len(), <[usize]>::len);
        let height = crate::ui_ext::selectable_text_row_height(ui, 28.0);
        let mut chosen = None;
        egui::ScrollArea::vertical()
            .id_salt("geography-features")
            .max_height((ui.available_height() * 0.3).max(height))
            .min_scrolled_height(0.0)
            .show_rows(ui, height, count, |ui, rows| {
                for row in rows {
                    let index = indices.map_or(row, |v| v[row]);
                    let feature = &self.document.features[index];
                    let label = format!("{} · {}", index + 1, feature.name);
                    if crate::ui_ext::selectable_text_row(
                        ui,
                        &label,
                        index == self.selected,
                        height,
                    )
                    .clicked()
                        && index != self.selected
                    {
                        chosen = Some(index);
                    }
                }
            });
        if let Some(index) = chosen {
            self.select(index);
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("geography-details")
            .auto_shrink([false, false])
            .min_scrolled_height(0.0)
            .show(ui, |ui| {
                if let Some(feature) = self.document.features.get(self.selected) {
                    ui.strong(&feature.name);
                    ui.label(format!(
                        "{} positions · {} segments",
                        feature.points,
                        feature.paths.len()
                    ));
                    if matches!(feature.kind, Kind::Line | Kind::Polygon) {
                        ui.label(format!(
                            "Spherical length {}",
                            self.config.geography.units.distance(feature.distance_m)
                        ));
                    }
                    if let Some([low, high]) = feature.elevation {
                        ui.label(format!(
                            "Supplied elevation {}",
                            self.config.geography.units.elevation_range(low, high)
                        ));
                    }
                    if let Some(sample) = self.current.and_then(|hit| self.sample(hit)) {
                        ui.separator();
                        ui.strong("Selected position");
                        ui.label(format!("Latitude {:.6}", sample.point.lat));
                        ui.label(format!("Longitude {:.6}", sample.point.lon));
                        if let Some(value) = sample.point.elevation {
                            ui.label(format!(
                                "Elevation {}",
                                self.config.geography.units.elevation(value)
                            ));
                        }
                        radiation::show_reading(ui, &sample.point);
                        if !sample.point.time.is_empty() {
                            ui.add(egui::Label::new(&sample.point.time).wrap());
                        }
                        ui.label(format!(
                            "Along feature {}",
                            self.config.geography.units.distance(sample.distance_m)
                        ));
                    }
                    for (name, value) in &feature.properties {
                        ui.strong(name);
                        ui.add(egui::Label::new(value).wrap());
                    }
                } else {
                    ui.label("No feature selected");
                }
                for note in &self.document.notes {
                    ui.add(egui::Label::new(note).wrap());
                }
            });
    }
}
