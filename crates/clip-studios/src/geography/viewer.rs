//! Viewer state and coordination of geography, terrain, and astronomy.

pub(super) mod activity;
mod assets_panel;
mod astronomy;
mod coverage;
mod profile;
#[cfg(test)]
mod tests;
mod toolbar;

use super::{
    detail, finder, geometry, gpu,
    labels::{paint_cities, paint_oilslick_legend, paint_scale_and_contour_overlay, show_position},
    map_camera,
    overlay::{self, Hit},
    radiation, sky,
    sky_state::SkyState,
    solar, terrain_download, tiles, timeline,
};
use crate::{
    geography::preview_hovered,
    geography_downloader::{AssetDownloader, DownloadPack, asset_workers, dir_size},
    icons::Icon,
    shell::{StudioPanelLayout, StudioShell},
    ui_appearance::WorkbenchColors,
};
use chrono::{DateTime, Utc};
use little_clip_core::{
    config::AppConfig,
    geography::{
        Document, Kind, Sample,
        basemap::{BasemapAssets, BasemapStyle, GlobeCamera},
    },
    jobs::task::Task,
    palette::AppPalette,
};
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum AssetsDialogTab {
    #[default]
    BaseMaps,
    Terrain,
    Astronomy,
    Licenses,
}

/// Gallery-owned interaction and drawing over the Earth surface.
pub trait PhotoLayer {
    fn status(&self, ui: &mut egui::Ui);
    fn pointer_in_row(&self, ui: &egui::Ui, rect: egui::Rect) -> bool;
    fn close_stack(&mut self);
    fn paint(
        &mut self,
        ui: &mut egui::Ui,
        background: &egui::Response,
        project: &dyn Fn(f64, f64) -> Option<[f32; 2]>,
    ) -> bool;
}

pub struct Viewer {
    radio_mode: bool,
    coverage: coverage::Planner,
    document: Document,
    overlay: overlay::Overlay,
    interpolate_gpx: bool,
    selected: usize,
    layer: Option<usize>,
    current: Option<Hit>,
    camera: GlobeCamera,
    moon_camera: Option<GlobeCamera>,
    solar_system: Option<solar::System>,
    trajectory: Option<Arc<solar::trajectory::Trajectory>>,
    world: Option<solar::world::World>,
    planet_guide: Option<solar::PlanetGuide>,
    world_maps: Arc<solar::assets::MapCache>,
    small_catalog: solar::SmallLibrary,
    spacecraft: solar::spacecraft::Library,
    hubble_selected: bool,
    finder: finder::Finder,
    found_place: Option<([f64; 2], Arc<str>)>,
    middle_drag: map_camera::MiddleDrag,
    style: BasemapStyle,
    show_country_borders: bool,
    show_state_borders: bool,
    labels: detail::LabelLayers,
    show_rivers: bool,
    show_roads: bool,
    show_contours: bool,
    contour_interval_m: Option<f32>,
    local_elev_range: [f32; 2],
    config: AppConfig,
    downloader: AssetDownloader,
    assets: Option<Arc<BasemapAssets>>,
    assets_job: Option<Task<(Arc<BasemapAssets>, u64, detail::Status)>>,
    prompt_dismissed: bool,
    show_assets_panel: bool,
    assets_tab: AssetsDialogTab,
    license_filter: String,
    tiles: tiles::Tiles,
    render_error: Option<String>,
    terrain_download: terrain_download::Regional,
    sky: SkyState,
    timeline: timeline::Timeline,
}

impl Viewer {
    pub fn relocate_file(&mut self, old: &Path, path: &Path) {
        // POI takes its title from the filename. GPX and GeoJSON keep metadata titles.
        if old
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("poi"))
        {
            self.document.title = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
        }
    }

    pub fn load(path: &Path, token: &AtomicBool) -> Result<Self, String> {
        let document = super::strip_preview::read(path, token)?;
        Ok(Self::from_named_document(path, document))
    }

    pub fn from_named_document(path: &Path, document: Document) -> Self {
        let interpolate_gpx = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("gpx"));
        let timeline = timeline::Timeline::new(&document);
        Self::from_document(document, timeline, interpolate_gpx)
    }

    pub fn load_poi_folder(path: &Path, cancelled: &AtomicBool) -> Result<Self, String> {
        let document = Document::from_poi_folder(path, cancelled)?;
        let timeline = timeline::Timeline::new(&document);
        Ok(Self::from_document(document, timeline, false))
    }

    pub fn from_trajectory(trajectory: solar::trajectory::Trajectory) -> Result<Self, String> {
        let document = Document::geojson(br#"{"type":"FeatureCollection","features":[]}"#)?;
        let timeline = timeline::Timeline::for_trajectory(trajectory.range());
        let mut viewer = Self::from_document(document, timeline, false);
        let trajectory = Arc::new(trajectory);
        let mut system = solar::System::new(solar::SUN);
        system.set_trajectory(Some(Arc::clone(&trajectory)));
        system.fit_trajectory();
        viewer.trajectory = Some(trajectory);
        viewer.solar_system = Some(system);
        Ok(viewer)
    }

    pub fn from_location(
        location: &little_clip_core::geography::places::Location,
    ) -> Result<Self, String> {
        let document = Document::from_location(location)?;
        let timeline = timeline::Timeline::new(&document);
        let mut viewer = Self::from_document(document, timeline, false);
        viewer.camera.zoom = location.kind.map_or(104.0, finder::place_zoom);
        Ok(viewer)
    }

    fn from_document(
        document: Document,
        timeline: timeline::Timeline,
        interpolate_gpx: bool,
    ) -> Self {
        Self::new(document, timeline, interpolate_gpx, AppConfig::load())
    }

    pub fn explorer(config: AppConfig) -> Self {
        let document = Document {
            title: String::new(),
            capture_time: None,
            features: Vec::new(),
            activity_plots: Vec::new(),
            track: Default::default(),
            source_epsg: Vec::new(),
            layers: Vec::new(),
            bounds: [0.0, 0.0, 1.0, 1.0],
            geographic_bounds: None,
            notes: Vec::new(),
            points: 0,
            samples: 0,
        };
        let timeline = timeline::Timeline::new(&document);
        Self::new(document, timeline, false, config)
    }

    fn new(
        document: Document,
        timeline: timeline::Timeline,
        interpolate_gpx: bool,
        config: AppConfig,
    ) -> Self {
        let selected = document
            .features
            .iter()
            .enumerate()
            .max_by_key(|(_, f)| f.points)
            .map_or(0, |(i, _)| i);
        let downloader = AssetDownloader::new(&config);
        let assets_dir = downloader.assets_dir.clone();
        let override_dir = downloader.terrain_override_dir.clone();
        let job = Task::start_unbounded(asset_workers(), move |cancel| {
            let assets = Arc::new(BasemapAssets::load_with_cancel(
                &assets_dir,
                override_dir.as_deref(),
                cancel,
            ));
            (
                assets,
                dir_size(&assets_dir),
                detail::Status::load(&assets_dir),
            )
        });

        let mut viewer = Self {
            overlay: overlay::Overlay::prepare(&document, interpolate_gpx),
            timeline,
            document,
            radio_mode: false,
            coverage: Default::default(),
            interpolate_gpx,
            selected,
            layer: None,
            current: None,
            camera: GlobeCamera::default(),
            moon_camera: None,
            solar_system: None,
            trajectory: None,
            world: None,
            planet_guide: None,
            world_maps: Arc::new(solar::assets::MapCache::new(downloader.assets_dir.clone())),
            small_catalog: Default::default(),
            spacecraft: Default::default(),
            hubble_selected: false,
            finder: Default::default(),
            found_place: None,
            middle_drag: Default::default(),
            style: BasemapStyle::Natural,
            show_country_borders: true,
            show_state_borders: true,
            labels: detail::LabelLayers {
                cities: true,
                detailed: false,
            },
            show_rivers: true,
            show_roads: true,
            show_contours: true,
            contour_interval_m: None,
            local_elev_range: [0.0, 1000.0],
            config,
            downloader,
            assets: None,
            assets_job: Some(job),
            prompt_dismissed: false,
            show_assets_panel: false,
            assets_tab: AssetsDialogTab::BaseMaps,
            license_filter: String::new(),
            tiles: tiles::Tiles::default(),
            render_error: None,
            terrain_download: terrain_download::Regional::default(),
            sky: SkyState::new(),
        };
        viewer.sky.reload(&viewer.downloader.assets_dir);
        viewer.fit_document();
        viewer.select(selected);
        viewer
    }

    pub fn reset_photo_folder(&mut self) {
        self.document.geographic_bounds = None;
        self.fit_document();
    }

    pub fn set_photo_bounds(&mut self, bounds: Option<[f64; 4]>) {
        self.document.geographic_bounds = bounds;
    }

    pub fn center_on_photo(&mut self, [lat, lon]: [f64; 2]) {
        self.camera.center_lat = lat.clamp(-89.9, 89.9);
        self.camera.center_lon = lon;
    }

    pub fn suspend(&mut self) {
        self.coverage.suspend();
        self.tiles.suspend();
        self.middle_drag = Default::default();
    }

    pub fn writes_pending(&self) -> bool {
        self.downloader.active.is_some()
    }

    pub fn select(&mut self, index: usize) {
        if index < self.document.features.len() {
            self.planet_guide = None;
            self.selected = index;
            self.current = self.document.features[index]
                .paths
                .first()
                .filter(|p| !p.is_empty())
                .map(|_| Hit {
                    feature: index,
                    path: 0,
                    point: 0,
                });
        }
    }

    fn return_to_map(&mut self) {
        self.solar_system = None;
        self.world = None;
        self.planet_guide = None;
        self.found_place = None;
        self.moon_camera = None;
    }

    fn layer_indices(&self) -> Option<&[usize]> {
        self.layer
            .and_then(|i| self.document.layers.get(i))
            .map(|(_, v)| v.as_slice())
    }

    fn select_layer(&mut self, index: Option<usize>) {
        self.layer = index.filter(|i| *i < self.document.layers.len());
        let indices = self.layer.map(|i| self.document.layers[i].1.as_slice());
        self.overlay.show_layer(indices);
        if let Some(&first) = indices.and_then(|v| v.first()) {
            self.select(first);
        }
        self.fit_document();
    }

    fn fit_document(&mut self) {
        self.return_to_map();
        let bounds = match self.layer_indices() {
            None => self.document.geographic_bounds,
            Some(indices) => little_clip_core::geography::geographic_bounds(
                indices
                    .iter()
                    .flat_map(|&i| self.document.features[i].paths.iter())
                    .flatten()
                    .map(|sample| [sample.point.lat, sample.point.lon]),
            ),
        };
        self.camera.fit_bounds(bounds);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, close: &mut bool, palette: &AppPalette) {
        if self
            .solar_system
            .as_mut()
            .is_some_and(|s| s.paint_beyond_web(ui, &self.world_maps))
        {
            return;
        }
        StudioShell::new("Geography", Icon::Globe, palette, close)
            .render_header(ui, |ui| self.header_controls(ui, palette, true));
        self.scene_ui(ui, palette, None);
    }

    pub fn explore(&mut self, ui: &mut egui::Ui, palette: &AppPalette, radio: bool) {
        if radio && !self.radio_mode {
            self.return_to_map();
        }
        if radio != self.radio_mode {
            self.coverage.open = radio;
            self.radio_mode = radio;
        }
        self.embedded(ui, palette, None);
    }

    pub fn photo_ui(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        photos: &mut dyn PhotoLayer,
    ) {
        self.embedded(ui, palette, Some(photos));
    }

    fn embedded(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        photos: Option<&mut (dyn PhotoLayer + '_)>,
    ) {
        if self
            .solar_system
            .as_mut()
            .is_some_and(|s| s.paint_beyond_web(ui, &self.world_maps))
        {
            return;
        }
        ui.horizontal_wrapped(|ui| self.header_controls(ui, palette, photos.is_none()));
        self.scene_ui(ui, palette, photos);
    }

    fn header_controls(&mut self, ui: &mut egui::Ui, palette: &AppPalette, allow_planning: bool) {
        if ui
            .add(
                clip_ui::buttons::ButtonRole::Secondary
                    .button_with_icon(Some(Icon::Search), "Find", palette)
                    .compact(),
            )
            .on_hover_text("Ctrl+F")
            .clicked()
        {
            self.finder.open();
        }
        if self.solar_system.is_none() && self.world.is_none() && self.moon_camera.is_none() {
            if allow_planning && !self.radio_mode {
                clip_ui::buttons::toggle(ui, &mut self.coverage.open, "Antenna coverage");
            }
            if ui
                .add(
                    clip_ui::buttons::ButtonRole::Secondary
                        .button("Solar system", palette)
                        .compact(),
                )
                .clicked()
            {
                self.open_solar_system(solar::SUN, ui.ctx());
            }
        } else if ui
            .add(
                clip_ui::buttons::ButtonRole::Secondary
                    .button("Earth map", palette)
                    .compact(),
            )
            .clicked()
        {
            self.return_to_map();
        }
        if self.downloader.active == Some(DownloadPack::SolarSystem) && !self.show_assets_panel {
            self.download_progress(ui, palette);
        }
    }

    fn prepare_scene(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        colors: WorkbenchColors,
        showing_earth: bool,
    ) {
        self.timeline.preview(None);
        if self.show_assets_panel
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.show_assets_panel = false;
        }
        if ui.is_enabled() {
            self.finder.shortcut(ui.ctx());
        }
        self.download_prompt_banner(ui, palette, colors, showing_earth);
        if self.show_assets_panel {
            self.assets_modal(ui.ctx(), palette, colors, showing_earth);
        }

        if let Some(world) = self.world.as_mut() {
            world.poll(ui.ctx(), &self.downloader.assets_dir, &self.world_maps);
        }
        self.prepare_small_catalog(ui.ctx());
    }

    fn scene_ui(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        photos: Option<&mut (dyn PhotoLayer + '_)>,
    ) {
        let colors = WorkbenchColors::from_palette(palette);
        let showing_earth = self.solar_system.is_none() && self.world.is_none();
        self.prepare_scene(ui, palette, colors, showing_earth);
        let planning = showing_earth && self.moon_camera.is_none() && self.coverage.open;
        if !planning {
            self.coverage.suspend();
        }
        let has_left_sidebar =
            planning || showing_earth && (photos.is_some() || !self.document.features.is_empty());
        let show_zoom_in_toolbar = showing_earth && (!has_left_sidebar || planning);
        let layout = StudioPanelLayout {
            left: has_left_sidebar,
            right: self.finder.open,
            bottom: true,
            bottom_height: timeline::HEIGHT,
            ..StudioPanelLayout::default()
        }
        .allocate_resizable(ui, palette, "geography/viewer");
        if let Some(right) = layout.right {
            let found = ui
                .scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
                    ui.set_clip_rect(right.intersect(ui.clip_rect()));
                    self.finder.ui(
                        ui,
                        &self.document,
                        finder::Catalogs {
                            sky: self.sky.assets.clone(),
                            small: self.small_catalog.catalog.clone(),
                            gaia: self
                                .solar_system
                                .as_ref()
                                .and_then(solar::System::gaia_sources),
                        },
                    )
                })
                .inner;
            if let Some(hit) = found {
                self.apply_found(hit, ui.ctx());
            }
        }
        if let Some(left) = layout.left {
            ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
                ui.set_clip_rect(left.intersect(ui.clip_rect()));
                if planning {
                    self.coverage_panel(ui, palette);
                } else if let Some(photos) = photos.as_deref() {
                    photos.status(ui);
                    self.zoom_controls(ui, palette);
                } else {
                    self.details(ui, palette);
                }
            });
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(layout.center), |ui| {
            ui.set_clip_rect(layout.center.intersect(ui.clip_rect()));
            self.toolbar(ui, palette, show_zoom_in_toolbar);

            if !self.paint_astronomy(ui, colors) {
                self.paint_map(ui, colors, photos);
            }
        });
        if let Some(bottom) = layout.bottom {
            self.paint_timeline(ui, bottom);
        }
    }

    fn paint_timeline(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        if let Some(system) = self.solar_system.as_mut()
            && system.show_galactic_timeline(
                ui,
                rect,
                self.sky
                    .assets
                    .as_ref()
                    .and_then(|a| a.star_catalog())
                    .and_then(|c| c.deep.volume.web.last())
                    .map(|row| row[3] < -1.),
            )
        {
            return;
        }
        let body = match (&self.solar_system, &self.world) {
            (Some(system), _) if system.center != solar::SUN => system.center,
            (None, Some(world)) => world.body.id,
            _ => solar::EARTH,
        };
        let source = match (body, self.sky.scene()) {
            (solar::EARTH | solar::MOON, Some(scene)) if scene.modeled_ephemeris => {
                Some("Approximate positions outside the DE440 ephemeris coverage")
            }
            (solar::EARTH | solar::MOON, Some(scene)) => Some(match scene.rotation_source {
                sky::RotationSource::Observed => "IERS observed Earth rotation",
                sky::RotationSource::Predicted => "IERS predicted Earth rotation",
                sky::RotationSource::Modeled => "Modeled Earth rotation",
            }),
            _ => None,
        };
        self.timeline.show(ui, rect, body, Utc::now(), source);
    }

    fn map_footer(
        &self,
        ui: &mut egui::Ui,
        colors: WorkbenchColors,
        available: egui::Rect,
    ) -> (f32, Option<egui::Rect>) {
        let feature = self.document.features.get(self.selected);
        let activity = !self.document.activity_plots.is_empty();
        let profile_visible = self.moon_camera.is_none()
            && (activity
                || feature.is_some_and(|feature| {
                    feature.kind != Kind::Point && feature.elevation.is_some() && feature.points > 1
                }));
        // Measure the bottom rows in their actual layout so wrapped labels,
        // legends and errors never compete with the map for the same space.
        let mut footer = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("map-footer")
                .max_rect(available)
                .layout(egui::Layout::bottom_up(egui::Align::Min)),
        );
        let profile = profile_visible.then(|| {
            footer
                .allocate_exact_size(
                    egui::vec2(available.width(), 160.0_f32.min(available.height() * 0.4)),
                    egui::Sense::hover(),
                )
                .0
        });
        let profile = if let Some(rect) = profile
            && activity
        {
            activity::paint(
                ui,
                rect,
                &self.document.activity_plots,
                colors,
                Some(self.config.geography.units),
            );
            None
        } else {
            profile
        };
        self.map_status(&mut footer);
        if let Some(error) = &self.render_error {
            footer.colored_label(colors.warning, error);
        }
        if self.style == BasemapStyle::Oilslick {
            paint_oilslick_legend(&mut footer, colors, self.config.geography.units);
        }
        if let Some(scale) = feature
            .and_then(|feature| feature.dose_rate)
            .map(radiation::DoseScale)
        {
            scale.legend(&mut footer);
        }
        (footer.available_height(), profile)
    }

    fn paint_map(
        &mut self,
        ui: &mut egui::Ui,
        colors: WorkbenchColors,
        mut photos: Option<&mut (dyn PhotoLayer + '_)>,
    ) {
        let mut available = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        available.max.y -= ui.spacing().item_spacing.y;
        if !available.is_positive() {
            return;
        }
        if self.moon_camera.is_none()
            && self.document.points == 0
            && !self.document.activity_plots.is_empty()
        {
            activity::paint(
                ui,
                available,
                &self.document.activity_plots,
                colors,
                Some(self.config.geography.units),
            );
            return;
        }
        let (map_height, profile) = self.map_footer(ui, colors, available);
        if map_height < 1.0 {
            return;
        }
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(available.width(), map_height),
            egui::Sense::click_and_drag(),
        );

        let size = [rect.width(), rect.height()];
        let lunar_radius = self.moon_camera.map(|_| map_camera::MOON_RADIUS_M);
        let camera = self.moon_camera.as_mut().unwrap_or(&mut self.camera);
        let departing = navigate_map(
            ui,
            &response,
            camera,
            lunar_radius,
            &mut self.middle_drag,
            photos.as_deref_mut(),
        );
        ui.painter_at(rect).rect_filled(rect, 3.0, colors.recessed);
        let slot = ui.painter_at(rect).add(egui::Shape::Noop);
        if let Some(camera) = self.moon_camera.as_mut() {
            map_camera::update_ground(camera, size, map_camera::MOON_RADIUS_M, |lat, lon| {
                self.tiles.lunar_height_at(lat, lon)
            });
            let mut frame = self.tiles.moon_frame(
                ui.ctx(),
                self.assets.as_ref(),
                &self.downloader.assets_dir,
                *camera,
                size,
            );
            frame.0.lunar_albedo = self.world.as_ref().and_then(solar::world::World::texture);
            self.paint_map_scale(ui, rect);
            self.paint_frame(ui, &response, slot, Some(frame), None);
            self.paint_tranquility_base(ui, &response);
            if departing && let Some(camera) = self.moon_camera {
                self.depart_solar_body(
                    solar::MOON,
                    camera,
                    &response,
                    self.solar_scene_time(ui.ctx()),
                );
            }
            return;
        }
        self.paint_earth_map(ui, &response, slot, profile, colors, photos);
        if departing {
            self.depart_solar_body(
                solar::EARTH,
                self.camera,
                &response,
                self.solar_scene_time(ui.ctx()),
            );
        }
    }

    fn paint_earth_map(
        &mut self,
        ui: &mut egui::Ui,
        response: &egui::Response,
        slot: egui::layers::ShapeIdx,
        profile: Option<egui::Rect>,
        colors: WorkbenchColors,
        photos: Option<&mut (dyn PhotoLayer + '_)>,
    ) {
        let rect = response.rect;
        let size = [rect.width(), rect.height()];
        let prepared = self.prepare_earth_frame(ui, rect);

        let frame = prepared.as_ref().map(|(frame, _)| frame);
        let detail_tiles = frame.map_or(&[][..], |frame| frame.details.as_slice());
        let surface = frame.and_then(|frame| frame.terrain.as_deref());
        let draped = map_camera::Draped::new(&self.camera, surface, size);
        let hit = self.paint_globe_map(ui, rect, colors, detail_tiles, draped);
        if self.coverage.open {
            self.coverage.paint(ui, response, &self.camera);
        } else if response.clicked()
            && let Some(hit) = hit
        {
            self.planet_guide = None;
            self.selected = hit.sample.feature;
            self.current = Some(hit.sample);
        }
        self.paint_selected_position(ui, rect, colors, draped);
        self.paint_found_place(ui, rect, colors, draped);

        let hovered = profile
            .and_then(|profile| self.profile_hover(ui, profile, colors))
            .or_else(|| {
                hit.map(|pick| {
                    if self.interpolate_gpx {
                        pick.time
                    } else {
                        self.sample(pick.sample)
                            .and_then(|sample| sample.point.instant())
                    }
                })
            });
        self.paint_map_scale(ui, rect);
        let over_photo = photos.is_some_and(|photos| {
            let project = |lat, lon| match draped {
                Some(pose) => pose.project(lat, lon),
                None => self.camera.project(lat, lon, rect.width(), rect.height()),
            };
            photos.paint(ui, response, &project)
        });
        self.paint_frame(
            ui,
            response,
            slot,
            prepared,
            hovered.or(over_photo.then_some(None)),
        );
    }

    fn apply_found(&mut self, hit: finder::Hit, ctx: &egui::Context) {
        match hit.target {
            finder::Target::Body(id) => self.select_solar_target(id, ctx),
            finder::Target::CatalogStar(star) => {
                self.heliocentric_system(ctx).approach_star(&star, ctx)
            }
            finder::Target::Mission(mission) => {
                self.hubble_selected |= mission.code == solar::missions::HUBBLE;
                self.heliocentric_system(ctx).select_mission(mission);
            }
            finder::Target::SmallBody(index) => {
                self.heliocentric_system(ctx).select_small_body(index)
            }
            finder::Target::Place(kind, [latitude, longitude]) => {
                self.return_to_map();
                self.camera.center_lat = latitude;
                self.camera.center_lon = longitude;
                self.camera.zoom = finder::place_zoom(kind);
                self.camera.orbit = Default::default();
                self.found_place = Some(([latitude, longitude], hit.label));
            }
            finder::Target::Region(outward, radius) => self
                .heliocentric_system(ctx)
                .look_at_region(outward, radius),
            finder::Target::DeepSky(_)
            | finder::Target::Star(_)
            | finder::Target::Constellation(_) => {
                if let Some(sight) = finder::Sight::from_hit(&hit) {
                    self.heliocentric_system(ctx).look_at_sky(sight);
                }
            }
            finder::Target::Feature(index) => {
                self.return_to_map();
                if self
                    .layer_indices()
                    .is_some_and(|indices| !indices.contains(&index))
                {
                    self.select_layer(None);
                }
                self.select(index);
                if let Some(point) = self
                    .current
                    .and_then(|sample| self.sample(sample))
                    .map(|sample| &sample.point)
                {
                    let (latitude, longitude) = (point.lat, point.lon);
                    self.camera.center_lat = latitude;
                    self.camera.center_lon = longitude;
                    self.camera.orbit = Default::default();
                }
            }
        }
        ctx.request_repaint();
    }

    fn paint_found_place(
        &self,
        ui: &egui::Ui,
        rect: egui::Rect,
        colors: WorkbenchColors,
        draped: Option<map_camera::Draped<'_>>,
    ) {
        let Some(([lat, lon], name)) = &self.found_place else {
            return;
        };
        let projected = match draped {
            Some(projector) => projector.project(*lat, *lon),
            None => self.camera.project(*lat, *lon, rect.width(), rect.height()),
        };
        let Some(point) = projected
            .map(|[x, y]| rect.min + egui::vec2(x, y))
            .filter(|p| rect.contains(*p))
        else {
            return;
        };
        let painter = ui.painter_at(rect);
        painter.circle_stroke(point, 7.5, egui::Stroke::new(2.0, colors.focus));
        painter.circle_filled(point, 2.5, colors.text_primary);
        let galley = painter.layout_no_wrap(
            name.to_string(),
            egui::FontId::proportional(13.0),
            colors.text_primary,
        );
        let label = egui::Rect::from_min_size(
            point + egui::vec2(10.0, -galley.size().y / 2.0),
            galley.size(),
        );
        painter.rect_filled(label.expand2(egui::vec2(4.0, 2.0)), 3.0, colors.recessed);
        painter.galley(label.min, galley, colors.text_primary);
    }

    fn prepare_earth_frame(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
    ) -> Option<(gpu::Frame, Result<(), String>)> {
        let size = [rect.width(), rect.height()];
        self.terrain_download.viewport = size;
        let mut prepared = self.tiles.prepare_frame(
            ui,
            rect,
            self.assets.as_ref(),
            self.downloader.transport.source.as_ref(),
            super::tiles::FrameOptions {
                labels: self.labels,
                camera: self.camera,
                style: self.style,
                contours: self.show_contours,
                layers: geometry::Layers {
                    countries: self.show_country_borders,
                    states: self.show_state_borders,
                    rivers: self.show_rivers,
                    roads: self.show_roads,
                },
            },
        );
        map_camera::follow_ground(&mut self.camera, &self.tiles, size);
        if let Some((frame, _)) = &mut prepared {
            if (frame.camera.orbit.target_height_m - self.camera.orbit.target_height_m).abs() > 0.5
                || (frame.camera.orbit.eye_ground_m - self.camera.orbit.eye_ground_m).abs() > 0.5
            {
                ui.ctx().request_repaint();
            }
            frame.camera = self.camera;
            gpu::prepare_surface(ui.ctx(), frame);
        }
        self.contour_interval_m = self.tiles.contour;
        self.local_elev_range = self.tiles.range;
        prepared
    }

    fn paint_selected_position(
        &self,
        ui: &egui::Ui,
        rect: egui::Rect,
        colors: WorkbenchColors,
        draped: Option<map_camera::Draped<'_>>,
    ) {
        if let Some(sample) = self.current.and_then(|hit| self.sample(hit))
            && let Some([px, py]) = match draped {
                Some(pose) => pose.project(sample.point.lat, sample.point.lon),
                None => self.camera.project(
                    sample.point.lat,
                    sample.point.lon,
                    rect.width(),
                    rect.height(),
                ),
            }
        {
            for copy in self.camera.world_shifts(rect.width(), rect.height()) {
                if self.camera.globe_blend() > 0.0 && copy != 0 {
                    continue;
                }
                let offset =
                    copy as f32 * self.camera.world_width_px(rect.width(), rect.height()) as f32;
                let point = egui::pos2(rect.left() + px + offset, rect.top() + py);
                if rect.contains(point) {
                    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                    painter.circle_stroke(point, 7.0, egui::Stroke::new(2.0_f32, colors.focus));
                    painter.circle_filled(point, 2.5, colors.text_primary);
                }
            }
        }
    }

    fn map_status(&self, ui: &mut egui::Ui) {
        if let Some(camera) = self.moon_camera {
            ui.label(format!("Offline Moon ({:.2}×)", camera.zoom))
                .on_hover_text(map_camera::CONTROLS);
            return;
        }
        let blend = self.camera.globe_blend();
        let projection = if self.camera.orbit.active() {
            "3D Terrain"
        } else if blend > 0.9 {
            "3D Globe"
        } else if blend < 0.1 {
            "2D Map"
        } else {
            "3D → 2D Transition"
        };
        let terrain =
            if self.downloader.status.has_gebco || self.downloader.status.local_hgt_count > 0 {
                "DEM loaded"
            } else {
                "Terrain unavailable"
            };
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "Offline {projection} ({:.2}×) · {terrain}",
                self.camera.zoom
            ))
            .on_hover_text(map_camera::CONTROLS);
            if self.downloader.transport.source.is_some()
                && (self.show_roads || self.labels.cities || self.labels.detailed)
            {
                ui.hyperlink_to(
                    &detail::manifest().attribution,
                    "https://docs.overturemaps.org/attribution/",
                );
            }
        });
    }

    fn paint_map_scale(&self, ui: &egui::Ui, rect: egui::Rect) {
        let painter = ui.painter_at(rect);
        let moon = self.moon_camera.is_some();
        let camera = self.moon_camera.as_ref().unwrap_or(&self.camera);
        paint_scale_and_contour_overlay(
            &painter,
            rect,
            camera,
            self.contour_interval_m.filter(|_| !moon),
            self.local_elev_range,
            self.config.geography.units,
            moon,
        );
    }

    fn paint_frame(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        slot: egui::layers::ShapeIdx,
        prepared: Option<(gpu::Frame, Result<(), String>)>,
        hovered: Option<Option<DateTime<Utc>>>,
    ) {
        let rect = response.rect;
        let moon = self.moon_camera.is_some();
        self.timeline.preview(hovered.flatten());
        let preview = self.timeline.rendered_time(ui.ctx());
        if let Some(guide) = &self.planet_guide {
            let time = preview.map_or_else(|| self.solar_scene_time(ui.ctx()), |p| p.time);
            guide.show(ui.ctx(), rect, time);
        }
        let Some((mut frame, result)) = prepared else {
            return;
        };
        frame.moon_view = moon;
        self.sky
            .prepare_frame(&mut frame, &self.timeline, preview, ui.ctx());
        if !moon
            && self.sky.magnetic_layers(solar::EARTH).field
            && let Some(earth) = solar::body(solar::EARTH)
        {
            let time = preview.map_or_else(|| self.solar_scene_time(ui.ctx()), |p| p.time);
            solar::magnetic::paint(ui, rect, earth, &self.camera, solar::scene_day(time));
        }
        let resolved = gpu::resolved_planets(&frame);
        self.world_maps.request_maps(
            ui.ctx(),
            true,
            sky::PLANET_IDS
                .into_iter()
                .zip(resolved)
                .filter_map(|(id, visible)| visible.then_some(id)),
        );
        frame.planet_maps = std::array::from_fn(|i| {
            resolved[i]
                .then(|| self.world_maps.preview(sky::PLANET_IDS[i]))
                .flatten()
        });
        if hovered.is_none() {
            self.show_sky_object(ui, response, &frame);
        }
        let error = gpu::paint_at(ui, rect, frame, Some(slot)).and(result).err();
        if self.render_error != error {
            self.render_error = error;
            ui.ctx().request_repaint();
        }
    }

    fn paint_globe_map(
        &self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        colors: WorkbenchColors,
        detail_tiles: &[(
            little_clip_core::geography::basemap::tiles::TileId,
            Arc<detail::Tile>,
        )],
        draped: Option<map_camera::Draped<'_>>,
    ) -> Option<overlay::Pick> {
        let painter = ui.painter_at(rect);
        let pointer = preview_hovered(ui, rect)
            .then(|| ui.input(|i| i.pointer.hover_pos()))
            .flatten();
        let mut hit = None;
        let camera = &self.camera;
        let flat = camera.globe_blend() == 0.0;
        let period = camera.world_width_px(rect.width(), rect.height());
        let cities = self.assets.as_deref().filter(|_| self.labels.cities);
        detail::paint_labels(
            ui,
            rect,
            self.camera,
            detail_tiles,
            self.labels,
            self.show_roads,
            draped,
        );
        for copy in camera.world_shifts(rect.width(), rect.height()) {
            if copy != 0
                && (!flat || (copy.abs() as f64 - 0.5) * period > rect.width() as f64 * 0.5 + 160.0)
            {
                continue;
            }
            let offset = (copy as f64 * period) as f32;
            if let Some(assets) = cities {
                paint_cities(
                    &painter,
                    rect,
                    camera,
                    assets,
                    offset,
                    (56, detail_tiles),
                    draped,
                );
            }
            let projection = overlay::Projection {
                camera,
                rect,
                offset,
                draped,
            };
            if let Some(candidate) =
                self.overlay
                    .paint_copy(&painter, projection, Some(self.selected), colors, pointer)
                && candidate.precedes(hit)
            {
                hit = Some(candidate);
            }
        }
        if let Some(hit) = hit
            && let Some(sample) = self.sample(hit.sample)
        {
            show_position(ui, &self.document.features[hit.sample.feature].name, sample);
        }
        hit
    }

    fn sample(&self, hit: Hit) -> Option<&Sample> {
        self.document
            .features
            .get(hit.feature)?
            .paths
            .get(hit.path)?
            .get(hit.point)
    }
}

fn navigate_map(
    ui: &egui::Ui,
    response: &egui::Response,
    camera: &mut GlobeCamera,
    lunar_radius: Option<f64>,
    middle: &mut map_camera::MiddleDrag,
    photos: Option<&mut (dyn PhotoLayer + '_)>,
) -> bool {
    let earth_photos = photos.filter(|_| lunar_radius.is_none());
    if earth_photos
        .as_deref()
        .is_some_and(|photos| photos.pointer_in_row(ui, response.rect))
    {
        *middle = Default::default();
        return false;
    }
    let zoom = camera.zoom;
    let departing = map_camera::navigate(camera, response, lunar_radius, middle);
    if let Some(photos) = earth_photos
        && (zoom != camera.zoom || response.dragged() || response.clicked())
    {
        photos.close_stack();
    }
    departing
}
