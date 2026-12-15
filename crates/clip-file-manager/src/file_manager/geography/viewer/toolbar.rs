//! Viewer controls and geographic feature details.

use super::super::{map_camera, radiation, solar};
use super::Viewer;
use little_clip_core::{
    geography::{
        Kind,
        basemap::{BasemapStyle, MAX_MAP_ZOOM, MIN_MAP_ZOOM, ProjectionMode},
    },
    palette::AppPalette,
};
use std::sync::Arc;

impl Viewer {
    pub(super) fn toolbar(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        show_zoom_controls: bool,
    ) {
        if let Some(sight) = self.sight.as_ref() {
            self.sky_toolbar(ui, palette, sight.title.clone());
        } else if let Some(center) = self.solar_system.as_ref().map(|view| view.center) {
            self.solar_toolbar(ui, palette, center);
        } else if self.moon_camera.is_some() {
            self.moon_toolbar(ui, palette);
        } else if self.world.is_some() {
            self.world_toolbar(ui, palette);
        } else {
            self.earth_toolbar(ui, palette, show_zoom_controls);
        }
    }

    fn sky_toolbar(&mut self, ui: &mut egui::Ui, palette: &AppPalette, title: Arc<str>) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Return to Earth"))
                .clicked()
            {
                self.select_solar_target(solar::EARTH, ui.ctx());
            }
            ui.separator();
            ui.strong(title.as_ref());
            self.shared_sky_controls(ui, palette);
        });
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
            for (label, mode) in [
                ("Auto 3D→2D", ProjectionMode::Auto),
                ("3D Globe", ProjectionMode::Globe3D),
                ("2D Map", ProjectionMode::Map2D),
            ] {
                if ui
                    .selectable_label(
                        self.camera.mode == mode && !self.camera.orbit.active(),
                        label,
                    )
                    .clicked()
                {
                    self.camera.mode = mode;
                    self.camera.orbit = Default::default();
                }
            }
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
            ui.checkbox(&mut self.sky.lighting, "Day and night");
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
            ui.strong(body.name);
            if let Some(radius) = body.radius {
                ui.label(format!("{radius:.1} km mean radius"));
            }
            self.shared_sky_controls(ui, palette);
            self.body_assets(ui, palette);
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
                self.select_solar_target(solar::EARTH, ui.ctx());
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
        let height = crate::ui_ext::selectable_text_row_height(ui, 28.0);
        let mut chosen = None;
        egui::ScrollArea::vertical()
            .id_salt("geography-features")
            .max_height((ui.available_height() * 0.3).max(height))
            .min_scrolled_height(0.0)
            .show_rows(ui, height, self.document.features.len(), |ui, rows| {
                for index in rows {
                    if crate::ui_ext::selectable_text_row(
                        ui,
                        &self.document.features[index].name,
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
