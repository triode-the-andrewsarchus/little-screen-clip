//! Asset installation controls and application of completed downloads.

use super::super::{detail, lunar_terrain, sky, solar};
use super::Viewer;
use crate::file_manager::geography_downloader::{DownloadPack, solar_download_bytes};
use crate::ui_appearance::WorkbenchColors;
use clip_ui::buttons::ButtonRole::{Primary, Secondary};
use little_clip_core::palette::AppPalette;

impl Viewer {
    pub(in crate::file_manager) fn poll_background(&mut self, ctx: &egui::Context) {
        if let Some(job) = &self.assets_job {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
            if let Some(result) = job.poll() {
                self.assets_job = None;
                match result {
                    Ok((loaded, disk_usage, transport)) => {
                        self.downloader.transport = transport;
                        self.downloader.disk_usage_bytes = disk_usage;
                        self.downloader.status = loaded.status();
                        self.assets = Some(loaded);
                    }
                    Err(error) => {
                        self.downloader.last_error =
                            Some(format!("Asset loading failed: {error:?}"))
                    }
                }
                ctx.request_repaint();
            }
        }
        self.sky.poll(ctx);
        let active = self.downloader.active;
        let downloaded = self.downloader.poll(ctx);
        if self.downloader.active.is_none() {
            self.refresh_downloaded_astronomy(active);
        }
        if let Some(downloaded) = downloaded {
            self.terrain_download.invalidate_coverage();
            if matches!(active, Some(DownloadPack::Sky | DownloadPack::StarCatalog)) {
                self.sky.reload(&self.downloader.assets_dir);
            }
            self.assets = Some(downloaded);
            ctx.request_repaint();
        }
    }

    fn refresh_downloaded_astronomy(&mut self, finished: Option<DownloadPack>) {
        match finished {
            Some(DownloadPack::MoonRelief) => self.tiles.notice_lunar_assets(),
            Some(DownloadPack::SolarSystem) => {
                self.world_maps.refresh_installed(None);
                self.tiles.notice_lunar_assets();
                self.sky.reload(&self.downloader.assets_dir);
                if let Some(world) = &mut self.world {
                    world.reload();
                }
                if let Some(system) = &mut self.solar_system {
                    system.reload_maps();
                }
            }
            Some(DownloadPack::World(id)) => {
                self.world_maps.refresh_installed(Some(id));
                if let Some(world) = &mut self.world {
                    world.reload();
                }
                if let Some(system) = &mut self.solar_system {
                    system.reload_maps();
                }
                if id == solar::MOON {
                    self.sky.reload(&self.downloader.assets_dir);
                }
            }
            _ => {}
        }
    }

    pub(super) fn body_assets(&mut self, ui: &mut egui::Ui) {
        let Some(world) = self.world.as_ref() else {
            return;
        };
        let Some((dataset, credit, source, bytes)) = solar::assets::information(world.body) else {
            return;
        };
        let pack = DownloadPack::World(world.body.id);
        let local_error = world.error.clone();
        let size = if bytes < 1_000_000 {
            format!("{:.0} kB", bytes as f64 / 1_000.0)
        } else {
            format!("{:.1} MB", bytes as f64 / 1_000_000.0)
        };
        if self.downloader.active == Some(pack) {
            self.download_progress(ui);
        } else if world.pending() {
            ui.label("Checking offline assets…");
        } else if world.installed() {
            ui.hyperlink_to(credit, source).on_hover_text(dataset);
        } else if ui
            .add_enabled(
                self.downloader.active.is_none(),
                egui::Button::new(format!("Download {} · {size}", dataset.to_lowercase())),
            )
            .on_hover_text(credit)
            .clicked()
        {
            self.downloader.start(pack, &self.config);
        }
        if let Some(error) = local_error.as_ref().or(self.downloader.last_error.as_ref()) {
            ui.label(error);
        }
    }

    pub(super) fn download_progress(&mut self, ui: &mut egui::Ui) {
        let progress = self.downloader.progress_snapshot();
        ui.add(
            egui::ProgressBar::new(progress.fraction)
                .text(progress.message)
                .desired_width(230.0),
        );
        if ui.button("Cancel").clicked() {
            self.downloader.cancel();
        }
    }

    pub(super) fn lunar_download(&mut self, ui: &mut egui::Ui) {
        let pack = DownloadPack::MoonRelief;
        if self.downloader.active == Some(pack) {
            self.download_progress(ui);
        } else if self.tiles.has_lunar_assets() {
            ui.hyperlink_to(
                "NASA LOLA elevation",
                "https://pds-geosciences.wustl.edu/missions/lro/lola.htm",
            )
            .on_hover_text("Lunar Reconnaissance Orbiter · ~118 m source elevation");
        } else if self.tiles.inspecting_lunar_assets() {
            ui.label("Checking Moon elevation…");
        } else if ui
            .add_enabled(
                self.downloader.active.is_none(),
                egui::Button::new(format!(
                    "Download Moon elevation · {:.2} GB",
                    lunar_terrain::BYTES as f64 / 1_000_000_000.0
                )),
            )
            .clicked()
        {
            self.downloader.start(pack, &self.config);
        }
        if self.downloader.active.is_none()
            && let Some(error) = &self.downloader.last_error
        {
            ui.label(error);
        }
    }

    pub(super) fn solar_offline_data(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Solar System data…", |ui| {
            ui.label(
                "Surface maps, orbital samples, Moon elevation, stars, and Earth night lighting.",
            );
            let total_gb = solar_download_bytes() as f64 / 1_000_000_000.0;
            ui.label(format!(
                "Up to {total_gb:.2} GB. Installed files are reused."
            ));
            if ui
                .add_enabled(
                    self.downloader.active.is_none(),
                    egui::Button::new("Get all Solar System data"),
                )
                .clicked()
            {
                self.downloader
                    .start(DownloadPack::SolarSystem, &self.config);
                ui.close();
            }
            ui.collapsing("Surface map sources", |ui| {
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .show(ui, |ui| {
                        for (body, credit, source) in solar::assets::map_sources() {
                            ui.hyperlink_to(format!("{body} · {credit}"), source);
                        }
                        ui.hyperlink_to(
                            "NASA LOLA elevation",
                            "https://pds-geosciences.wustl.edu/missions/lro/lola.htm",
                        );
                        ui.hyperlink_to("JPL Horizons orbital data", solar::assets::HORIZONS);
                    });
            });
            if let Some(errors) = &self.downloader.solar_errors {
                if errors.is_empty() {
                    ui.label("All Solar System data is installed.");
                } else {
                    ui.collapsing(format!("Download issues ({})", errors.len()), |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(180.0)
                            .show(ui, |ui| {
                                for error in errors {
                                    ui.label(error);
                                }
                            });
                    });
                }
            }
        });
    }

    pub(super) fn download_prompt_banner(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        colors: WorkbenchColors,
        earth_view: bool,
    ) {
        if self.assets_job.is_some() {
            ui.label("Loading offline map assets…");
            return;
        }
        let needs_prompt = earth_view
            && self.config.geography.prompt_on_open
            && !self.downloader.status.has_quick_start()
            && !self.prompt_dismissed;
        if !needs_prompt
            && !self.show_assets_panel
            && self.downloader.active.is_none()
            && self.downloader.last_error.is_none()
        {
            return;
        }
        egui::Frame::NONE
            .fill(colors.recessed)
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if let Some(pack) = self.downloader.active {
                        self.active_download(ui, palette, pack);
                        return;
                    }
                    if needs_prompt {
                        self.quick_start_prompt(ui, palette);
                    }
                    if self.show_assets_panel {
                        ui.separator();
                        self.basemap_packs(ui, palette);
                        ui.separator();
                        ui.strong("Additional packs");
                        self.optional_assets(ui, palette, colors);
                    }
                    if let Some(err) = &self.downloader.last_error {
                        ui.colored_label(colors.warning, err);
                    }
                });
                if earth_view && self.show_assets_panel && self.downloader.active.is_none() {
                    self.terrain_download.ui(
                        ui,
                        self.camera,
                        self.assets.as_ref(),
                        &self.config,
                        &mut self.downloader,
                    );
                }
            });
    }

    fn active_download(&mut self, ui: &mut egui::Ui, palette: &AppPalette, pack: DownloadPack) {
        let progress = self.downloader.progress_snapshot();
        ui.strong(pack.label());
        ui.add(
            egui::ProgressBar::new(progress.fraction)
                .desired_width(180.0)
                .text(format!("Overall {:.1}%", 100.0 * progress.fraction)),
        );
        ui.label(progress.message);
        if ui
            .add(Secondary.button("Cancel", palette).compact())
            .clicked()
        {
            self.downloader.cancel();
        }
    }

    fn quick_start_prompt(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        ui.strong("Download offline globe & map basemap?");
        ui.label(format!(
            "Assets folder: {} (configurable in config.toml [geography])",
            self.downloader.assets_dir.display()
        ));
        for (role, label, pack) in [
            (
                Primary,
                "Download Quick Start (NE2 + Cities ≥ 250k)",
                DownloadPack::QuickStart,
            ),
            (Secondary, "Get all base maps", DownloadPack::All),
        ] {
            if ui.add(role.button(label, palette).compact()).clicked() {
                self.downloader.start(pack, &self.config);
            }
        }
        if ui
            .add(Secondary.button("Not now", palette).compact())
            .clicked()
        {
            self.prompt_dismissed = true;
        }
    }

    fn basemap_packs(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        let st = &self.downloader.status;
        let used_gb = self.downloader.disk_usage_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        let budget_gb = self.downloader.all_limit_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        ui.label(format!(
            "Installed: {used_gb:.2} GiB · Get all limit: {budget_gb:.1} GiB per run · NE2: {} · Cities: {} · Borders: {} · Roads/Lakes: {} · GRWL: {} · Masks: {} · GSHHG: {} · GEBCO: {} · LandCover: {} · Local HGT: {}",
            yes_no(st.has_ne2),
            yes_no(st.has_cities),
            yes_no(st.has_borders),
            yes_no(st.has_roads_lakes),
            yes_no(st.has_grwl),
            yes_no(st.has_grwl_masks),
            yes_no(st.has_gshhg),
            if st.has_full_gebco { "15″" } else if st.has_gebco { "overview only" } else { "no" },
            yes_no(st.has_land_cover),
            st.local_hgt_count
        ));
        let packs = [
            (st.has_ne2, "Get NE2 + Cities", DownloadPack::QuickStart),
            (st.has_borders, "Get Borders (~7 MB)", DownloadPack::Borders),
            (
                st.has_roads_lakes,
                "Get Roads & Lakes (~55 MB)",
                DownloadPack::RoadsAndLakes,
            ),
            (
                st.has_grwl,
                "Get GRWL Widths (43 MB)",
                DownloadPack::GrwlSummary,
            ),
            (
                st.has_grwl_masks,
                "Get GRWL 30m Masks (394 MB)",
                DownloadPack::GrwlMasks,
            ),
            (
                st.has_gshhg,
                "Get GSHHG Water (~113 MB)",
                DownloadPack::WaterOutlines,
            ),
            (
                st.has_full_gebco,
                "Get GEBCO 15″ Terrain (~3.26 GB)",
                DownloadPack::TerrainGebco,
            ),
            (
                st.has_land_cover,
                "Get Land Cover (~337 MB)",
                DownloadPack::LandCover,
            ),
            (
                st.has_hydrorivers,
                "Get HydroRIVERS (~544 MB)",
                DownloadPack::HydroRivers,
            ),
        ];
        if (!st.has_cities || packs.iter().any(|&(installed, _, _)| !installed))
            && ui
                .add(Primary.button("Get all base maps", palette).compact())
                .clicked()
        {
            self.downloader.start(DownloadPack::All, &self.config);
        }
        for (_, label, pack) in packs.into_iter().filter(|&(installed, _, _)| !installed) {
            let mut button = ui.add(Secondary.button(label, palette).compact());
            if pack == DownloadPack::LandCover {
                button = button.on_hover_text("Importing land cover requires GDAL 3.7+ (gdalwarp) with NetCDF support. Other map layers download independently.");
            }
            if button.clicked() {
                self.downloader.start(pack, &self.config);
            }
        }
    }

    fn optional_assets(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        colors: WorkbenchColors,
    ) {
        self.solar_offline_data(ui);
        self.transport_assets(ui, palette);
        let sky_download = match &self.sky.assets {
            None => Some(format!(
                "Get Sky & Earth Lighting (~{:.0} MB)",
                sky::PACK_BYTES as f64 / 1e6
            )),
            Some(assets) if assets.night.is_none() => Some("Complete Sky & Earth Lighting".into()),
            Some(_) => None,
        };
        if let Some(label) = sky_download
            && ui
                .add_enabled(
                    !self.sky.is_loading(),
                    clip_ui::buttons::ButtonRole::Secondary
                        .button(label, palette)
                        .compact(),
                )
                .clicked()
        {
            self.downloader.start(DownloadPack::Sky, &self.config);
        }
        ui.end_row();
        self.star_catalog_assets(ui, palette, colors);
        ui.end_row();
        ui.hyperlink_to(
            "JPL DE440",
            "https://naif.jpl.nasa.gov/pub/naif/generic_kernels/spk/planets/de440.bsp",
        );
        ui.hyperlink_to("NASA star map", "https://svs.gsfc.nasa.gov/4851/");
        ui.hyperlink_to("NASA Moon albedo", "https://svs.gsfc.nasa.gov/4720/");
        ui.hyperlink_to(
            "NASA ΔT uncertainty",
            "https://eclipse.gsfc.nasa.gov/SEcat5/uncertainty.html",
        );
        if let Some(error) = &self.sky.error {
            ui.colored_label(colors.warning, format!("Sky assets: {error}"));
        }
    }

    pub(super) fn star_catalog_assets(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        colors: WorkbenchColors,
    ) {
        ui.hyperlink_to(
            "Stellarium team · Modern figures",
            sky::catalog::STELLARIUM_CREDIT,
        );
        ui.hyperlink_to(
            "David Nash / Astronexus · HYG v4.1",
            sky::catalog::HYG_CREDIT,
        );
        ui.hyperlink_to(
            "CC BY-SA 4.0",
            "https://creativecommons.org/licenses/by-sa/4.0/",
        );
        let Some(assets) = &self.sky.assets else {
            return;
        };
        if assets.star_catalog().is_some() {
            return;
        }
        if let Err(error) = &assets.catalog {
            ui.colored_label(colors.warning, format!("Star catalog: {error}"));
        }
        if ui
            .add_enabled(
                !self.sky.is_loading(),
                clip_ui::buttons::ButtonRole::Secondary
                    .button(
                        format!(
                            "Get Constellations & Star Catalog ({:.2} MB)",
                            sky::catalog::DOWNLOAD_BYTES as f64 / 1e6
                        ),
                        palette,
                    )
                    .compact(),
            )
            .clicked()
        {
            self.downloader
                .start(DownloadPack::StarCatalog, &self.config);
        }
    }

    fn transport_assets(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        let status = &self.downloader.transport;
        let manifest = detail::manifest();
        if status.source.is_some() {
            ui.label(format!(
                "Detailed Transportation · {:.2} GiB installed · {}",
                status.bytes as f64 / (1u64 << 30) as f64,
                manifest.release
            ));
            ui.hyperlink_to(
                &manifest.attribution,
                "https://docs.overturemaps.org/attribution/",
            );
            return;
        }
        let gib = (1u64 << 30) as f64;
        ui.label(format!(
            "Global Overture {} · estimated {:.0} GiB installed, {:.0} GiB peak during import",
            manifest.release,
            detail::ESTIMATED_FINAL as f64 / gib,
            detail::ESTIMATED_PEAK as f64 / gib,
        ));
        let label = if status.bytes == 0 {
            "Get Detailed Transportation"
        } else {
            "Resume Detailed Transportation"
        };
        if ui
            .add_enabled(
                self.assets_job.is_none(),
                clip_ui::buttons::ButtonRole::Secondary
                    .button(
                        format!(
                            "{label} ({:.2} GB total)",
                            detail::DOWNLOAD_BYTES as f64 / 1e9
                        ),
                        palette,
                    )
                    .compact(),
            )
            .clicked()
        {
            self.downloader
                .start(DownloadPack::DetailedTransportation, &self.config);
        }
        ui.hyperlink_to(
            &manifest.attribution,
            "https://docs.overturemaps.org/attribution/",
        );
    }
}

fn yes_no(v: bool) -> &'static str {
    if v { "ok" } else { "missing" }
}
