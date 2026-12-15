//! Asset installation controls, organized download modal, and sources/licenses viewer.

use super::super::{detail, lunar_terrain, sky, solar};
use super::{AssetsDialogTab, Viewer};
use crate::file_manager::geography_downloader::{DownloadPack, solar_download_bytes};
use crate::ui_appearance::WorkbenchColors;
use clip_ui::buttons::ButtonRole::{Primary, Secondary};
use clip_ui::icons::Icon;
use clip_ui::ui_ext::{
    CONTROL_CORNER_RADIUS, CONTROL_ICON_SIZE, LOADING_SHOW_DELAY_SECS, SMALL_FONT_SIZE, SPACE_SM,
    SPACE_XS, SUBHEADING_FONT_SIZE, badge_pill, debounced_busy, empty_state, icon_button,
    section_header,
};
use clip_ui::ui_tabs::{Tab, TabBar};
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

    pub(super) fn body_assets(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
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
        let show_checking = debounced_busy(
            ui.ctx(),
            ui.scope_id().with("geo-body-assets-check"),
            self.downloader.active != Some(pack) && world.pending(),
            LOADING_SHOW_DELAY_SECS,
        );
        if self.downloader.active == Some(pack) {
            self.download_progress(ui, palette);
        } else if world.pending() {
            if show_checking {
                ui.label("Checking offline assets…");
            }
        } else if world.installed() {
            ui.hyperlink_to(credit, source).on_hover_text(dataset);
        } else if ui
            .add_enabled(
                self.downloader.active.is_none(),
                Secondary
                    .button(
                        format!("Download {} · {size}", dataset.to_lowercase()),
                        palette,
                    )
                    .compact(),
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

    pub(super) fn download_progress(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        let progress = self.downloader.progress_snapshot();
        ui.add(
            egui::ProgressBar::new(progress.fraction)
                .text(progress.message)
                .desired_width(220.0),
        );
        if ui
            .add(Secondary.button("Cancel", palette).compact())
            .clicked()
        {
            self.downloader.cancel();
        }
    }

    pub(super) fn lunar_download(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        let pack = DownloadPack::MoonRelief;
        let show_checking = debounced_busy(
            ui.ctx(),
            ui.scope_id().with("geo-lunar-assets-check"),
            self.downloader.active != Some(pack)
                && !self.tiles.has_lunar_assets()
                && self.tiles.inspecting_lunar_assets(),
            LOADING_SHOW_DELAY_SECS,
        );
        if self.downloader.active == Some(pack) {
            self.download_progress(ui, palette);
        } else if self.tiles.has_lunar_assets() {
            ui.hyperlink_to(
                "NASA LOLA elevation",
                "https://pds-geosciences.wustl.edu/missions/lro/lola.htm",
            )
            .on_hover_text("Lunar Reconnaissance Orbiter · ~118 m source elevation");
        } else if self.tiles.inspecting_lunar_assets() {
            if show_checking {
                ui.label("Checking Moon elevation…");
            }
        } else if ui
            .add_enabled(
                self.downloader.active.is_none(),
                Secondary
                    .button(
                        format!(
                            "Download Moon elevation · {:.2} GB",
                            lunar_terrain::BYTES as f64 / 1_000_000_000.0
                        ),
                        palette,
                    )
                    .compact(),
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

    pub(super) fn download_prompt_banner(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        colors: WorkbenchColors,
        earth_view: bool,
    ) {
        let show_loading = debounced_busy(
            ui.ctx(),
            ui.scope_id().with("geo-assets-load"),
            self.assets_job.is_some(),
            LOADING_SHOW_DELAY_SECS,
        );
        if self.assets_job.is_some() {
            if !show_loading {
                return;
            }
        } else if self.show_assets_panel {
            return;
        }
        let needs_prompt = self.assets_job.is_none()
            && earth_view
            && self.config.geography.prompt_on_open
            && !self.downloader.status.has_quick_start()
            && !self.prompt_dismissed;
        if !show_loading
            && !needs_prompt
            && self.downloader.active.is_none()
            && self.downloader.last_error.is_none()
        {
            return;
        }
        let host_rect = ui.available_rect_before_wrap();
        egui::Area::new(ui.scope_id().with("geo-download-banner"))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(egui::pos2(
                host_rect.center().x,
                (host_rect.bottom() - super::super::timeline::HEIGHT - 8.0)
                    .max(host_rect.top() + 44.0),
            ))
            .show(ui.ctx(), |ui| {
                ui.set_max_width((host_rect.width() - 24.0).max(160.0));
                egui::Frame::NONE
                    .fill(colors.panel)
                    .stroke(egui::Stroke::new(1.0_f32, colors.border_subtle))
                    .corner_radius(egui::CornerRadius::from(CONTROL_CORNER_RADIUS))
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if show_loading {
                                ui.add(egui::Spinner::new().size(CONTROL_ICON_SIZE));
                                ui.label(
                                    egui::RichText::new("Loading offline map assets…")
                                        .small()
                                        .color(colors.text_muted),
                                );
                                return;
                            }
                            if let Some(pack) = self.downloader.active {
                                let progress = self.downloader.progress_snapshot();
                                ui.strong(pack.label());
                                ui.add(
                                    egui::ProgressBar::new(progress.fraction)
                                        .desired_width(180.0)
                                        .text(format!("{:.1}%", 100.0 * progress.fraction)),
                                );
                                ui.label(
                                    egui::RichText::new(progress.message)
                                        .small()
                                        .color(colors.text_muted),
                                );
                                if ui
                                    .add(Secondary.button("Details…", palette).compact())
                                    .clicked()
                                {
                                    self.show_assets_panel = true;
                                }
                                if ui
                                    .add(Secondary.button("Cancel", palette).compact())
                                    .clicked()
                                {
                                    self.downloader.cancel();
                                }
                                return;
                            }
                            if needs_prompt {
                                ui.strong("Download offline globe & map basemap?");
                                if ui
                                    .add(
                                        Primary
                                            .button("Quick Start (NE2 + Cities)", palette)
                                            .compact(),
                                    )
                                    .clicked()
                                {
                                    self.downloader
                                        .start(DownloadPack::QuickStart, &self.config);
                                }
                                if ui
                                    .add(Secondary.button("Manage Assets…", palette).compact())
                                    .on_hover_text(format!(
                                        "Assets folder: {} (configurable in config.toml [geography])",
                                        self.downloader.assets_dir.display()
                                    ))
                                    .clicked()
                                {
                                    self.show_assets_panel = true;
                                }
                                if ui
                                    .add(Secondary.button("Not now", palette).compact())
                                    .clicked()
                                {
                                    self.prompt_dismissed = true;
                                }
                            }
                            if let Some(err) = &self.downloader.last_error {
                                Icon::Alert.ui(ui, CONTROL_ICON_SIZE, colors.warning);
                                ui.colored_label(colors.warning, err);
                                if ui
                                    .add(Secondary.button("Dismiss", palette).compact())
                                    .clicked()
                                {
                                    self.downloader.last_error = None;
                                }
                            }
                        });
                    });
            });
    }

    pub(super) fn assets_modal(
        &mut self,
        ctx: &egui::Context,
        palette: &AppPalette,
        colors: WorkbenchColors,
        earth_view: bool,
    ) {
        let viewport = ctx.viewport_rect();
        let min_size = egui::vec2(480.0, 360.0);
        let max_size = (viewport.size() - egui::vec2(32.0, 32.0)).max(min_size);
        let mut open = self.show_assets_panel;
        egui::Window::new("Offline Assets & Licenses")
            .id(egui::Id::unique("geography_assets_modal"))
            .open(&mut open)
            .title_bar(false)
            .collapsible(false)
            .resizable(true)
            .default_pos(viewport.center())
            .pivot(egui::Align2::CENTER_CENTER)
            .default_size(egui::vec2(700.0, 560.0))
            .min_size(min_size)
            .max_size(max_size)
            .frame(clip_ui::ui_ext::modal_window_frame(ctx, palette))
            .show(ctx, |ui| {
                let used_gb = self.downloader.disk_usage_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
                let pack_gb = self.downloader.pack_limit_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
                let budget_gb = self.downloader.all_limit_bytes as f64 / (1024.0 * 1024.0 * 1024.0);

                ui.horizontal(|ui| {
                    Icon::Globe.ui(ui, 18.0, colors.accent);
                    ui.label(
                        egui::RichText::new("Offline Assets & Licenses")
                            .size(SUBHEADING_FONT_SIZE)
                            .strong()
                            .color(colors.text_primary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                icon_button(
                                    Icon::Close,
                                    CONTROL_ICON_SIZE,
                                    colors.raised,
                                    Some(colors.text_secondary),
                                    palette,
                                )
                                .compact(),
                            )
                            .on_hover_text("Close (Esc)")
                            .clicked()
                        {
                            self.show_assets_panel = false;
                        }
                        badge_pill(ui, &format!("{used_gb:.2} GiB used"), None, palette);
                    });
                });

                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    let path_text = format!("Folder: {}", self.downloader.assets_dir.display());
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(path_text)
                                .size(SMALL_FONT_SIZE)
                                .color(colors.text_muted),
                        )
                        .truncate(),
                    )
                    .on_hover_text("Configurable in config.toml [geography]");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "Batch {budget_gb:.1} GiB · Pack {pack_gb:.1} GiB"
                            ))
                            .size(SMALL_FONT_SIZE)
                            .color(colors.text_muted),
                        );
                    });
                });

                if let Some(pack) = self.downloader.active {
                    ui.add_space(SPACE_SM);
                    let progress = self.downloader.progress_snapshot();
                    egui::Frame::NONE
                        .fill(colors.recessed)
                        .stroke(egui::Stroke::new(1.0_f32, colors.accent))
                        .corner_radius(egui::CornerRadius::from(CONTROL_CORNER_RADIUS))
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.strong(pack.label());
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add(Secondary.button("Cancel", palette).compact())
                                            .clicked()
                                        {
                                            self.downloader.cancel();
                                        }
                                    },
                                );
                            });
                            ui.add_space(SPACE_XS);
                            ui.add(
                                egui::ProgressBar::new(progress.fraction)
                                    .desired_width(ui.available_width())
                                    .text(format!("{:.1}%", 100.0 * progress.fraction)),
                            );
                            ui.add_space(SPACE_XS);
                            ui.label(
                                egui::RichText::new(progress.message)
                                    .size(SMALL_FONT_SIZE)
                                    .color(colors.text_muted),
                            );
                        });
                }

                if let Some(err) = self.downloader.last_error.clone() {
                    ui.add_space(SPACE_SM);
                    egui::Frame::NONE
                        .fill(colors.recessed)
                        .stroke(egui::Stroke::new(1.0_f32, colors.warning))
                        .corner_radius(egui::CornerRadius::from(CONTROL_CORNER_RADIUS))
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                Icon::Alert.ui(ui, CONTROL_ICON_SIZE, colors.warning);
                                ui.colored_label(colors.warning, err);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add(Secondary.button("Dismiss", palette).compact())
                                            .clicked()
                                        {
                                            self.downloader.last_error = None;
                                        }
                                    },
                                );
                            });
                        });
                }

                ui.add_space(SPACE_SM);
                let tabs = [
                    Tab::new(AssetsDialogTab::BaseMaps, "Base Maps").icon(Icon::Map),
                    Tab::new(AssetsDialogTab::Terrain, "Terrain").icon(Icon::Layers),
                    Tab::new(AssetsDialogTab::Astronomy, "Astronomy").icon(Icon::Star),
                    Tab::new(AssetsDialogTab::Licenses, "Sources & Licenses").icon(Icon::Info),
                ];
                if let Some(next_tab) =
                    TabBar::new("geo_assets_tabs", self.assets_tab, &tabs, palette)
                        .fill_width()
                        .show(ui)
                {
                    self.assets_tab = next_tab;
                }

                ui.add_space(SPACE_SM);
                egui::ScrollArea::vertical()
                    .id_salt(("geo_assets_body", self.assets_tab as u8))
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.assets_tab {
                        AssetsDialogTab::BaseMaps => self.base_maps_tab(ui, palette, colors),
                        AssetsDialogTab::Terrain => {
                            self.terrain_tab(ui, palette, colors, earth_view)
                        }
                        AssetsDialogTab::Astronomy => self.astronomy_tab(ui, palette, colors),
                        AssetsDialogTab::Licenses => self.licenses_tab(ui, palette, colors),
                    });
            });
        self.show_assets_panel &= open;
    }

    fn base_maps_tab(&mut self, ui: &mut egui::Ui, palette: &AppPalette, colors: WorkbenchColors) {
        let st = self.downloader.status.clone();
        let transport_installed = self.downloader.transport.source.is_some();
        let transport_bytes = self.downloader.transport.bytes;
        let installed_flags = [
            st.has_ne2 && st.has_cities,
            st.has_borders,
            st.has_roads_lakes,
            st.has_gshhg,
            st.has_grwl,
            st.has_grwl_masks,
            st.has_hydrorivers,
            st.has_land_cover,
            transport_installed,
        ];
        let installed_count = installed_flags.into_iter().filter(|&v| v).count();
        let core_missing = !st.has_cities
            || !st.has_ne2
            || !st.has_borders
            || !st.has_roads_lakes
            || !st.has_grwl
            || !st.has_grwl_masks
            || !st.has_gshhg
            || !st.has_full_gebco
            || !st.has_land_cover
            || !st.has_hydrorivers;

        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("{installed_count} of 9 packs installed"))
                    .color(colors.text_muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if core_missing
                    && ui
                        .add_enabled(
                            self.downloader.active.is_none(),
                            Primary.button("Get all base maps", palette).compact(),
                        )
                        .clicked()
                {
                    self.downloader.start(DownloadPack::All, &self.config);
                }
            });
        });
        ui.add_space(SPACE_SM);

        let packs = [
            (
                st.has_ne2 && st.has_cities,
                "Natural Earth & Cities",
                "Global coastlines, shaded relief, and cities ≥ 250k",
                "Compact bundle",
                DownloadPack::QuickStart,
                None,
            ),
            (
                st.has_borders,
                "Borders & Coastlines",
                "Country and state/province administrative boundaries",
                "~7 MB",
                DownloadPack::Borders,
                None,
            ),
            (
                st.has_roads_lakes,
                "Roads & Lakes",
                "Major highway networks and freshwater lakes",
                "~55 MB",
                DownloadPack::RoadsAndLakes,
                None,
            ),
            (
                st.has_gshhg,
                "GSHHG Water Outlines",
                "High-resolution shoreline and inland water polygons",
                "~113 MB",
                DownloadPack::WaterOutlines,
                None,
            ),
            (
                st.has_grwl,
                "GRWL River Widths",
                "Global River Widths from Landsat summary vectors",
                "43 MB",
                DownloadPack::GrwlSummary,
                None,
            ),
            (
                st.has_grwl_masks,
                "GRWL 30m Water Masks",
                "High-detail 30 m river surface water masks",
                "394 MB",
                DownloadPack::GrwlMasks,
                None,
            ),
            (
                st.has_hydrorivers,
                "HydroRIVERS Network",
                "Global hydrographic river centerline network",
                "~544 MB",
                DownloadPack::HydroRivers,
                None,
            ),
            (
                st.has_land_cover,
                "Land Cover",
                "Global land-cover raster (requires GDAL 3.7+ with NetCDF)",
                "~337 MB",
                DownloadPack::LandCover,
                Some("Importing land cover requires GDAL 3.7+ (gdalwarp) with NetCDF support."),
            ),
        ];

        let busy = self.downloader.active.is_some();
        for (installed, title, description, size_label, pack, tooltip) in packs {
            if render_pack_row(
                ui,
                title,
                description,
                size_label,
                if installed {
                    PackRowState::Installed("Installed")
                } else {
                    PackRowState::Action("Download", !busy)
                },
                tooltip,
                palette,
                colors,
            ) {
                self.downloader.start(pack, &self.config);
            }
            ui.add_space(SPACE_XS);
        }

        let manifest = detail::manifest();
        let gib = (1u64 << 30) as f64;
        let (transport_desc, transport_size, transport_state) = if transport_installed {
            (
                format!(
                    "Overture {} detailed roads, rail, ferries, and local names",
                    manifest.release
                ),
                format!("{:.2} GiB", transport_bytes as f64 / gib),
                PackRowState::Installed("Installed"),
            )
        } else {
            let action = if transport_bytes == 0 {
                "Download"
            } else {
                "Resume"
            };
            (
                format!(
                    "Global Overture {} · ~{:.0} GiB installed, {:.0} GiB peak during import",
                    manifest.release,
                    detail::ESTIMATED_FINAL as f64 / gib,
                    detail::ESTIMATED_PEAK as f64 / gib,
                ),
                format!("{:.2} GB", detail::DOWNLOAD_BYTES as f64 / 1e9),
                PackRowState::Action(action, self.assets_job.is_none() && !busy),
            )
        };
        if render_pack_row(
            ui,
            "Detailed Transportation (Overture)",
            &transport_desc,
            &transport_size,
            transport_state,
            None,
            palette,
            colors,
        ) {
            self.downloader
                .start(DownloadPack::DetailedTransportation, &self.config);
        }
    }

    fn terrain_tab(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        colors: WorkbenchColors,
        earth_view: bool,
    ) {
        let st = self.downloader.status.clone();
        let busy = self.downloader.active.is_some();

        section_header(ui, "Global Elevation", palette);
        let gebco_state = if st.has_full_gebco {
            PackRowState::Installed("Installed (15″)")
        } else if st.has_gebco {
            PackRowState::WarningWithAction("Overview only", "Download", !busy)
        } else {
            PackRowState::Action("Download", !busy)
        };
        if render_pack_row(
            ui,
            "GEBCO 15″ Global Terrain",
            "Global bathymetry and land elevation for relief, hillshade, and hypsometric views",
            "~3.26 GB",
            gebco_state,
            None,
            palette,
            colors,
        ) {
            self.downloader
                .start(DownloadPack::TerrainGebco, &self.config);
        }

        ui.add_space(SPACE_SM);
        section_header(ui, "Regional 1″ Terrain (~30 m)", palette);
        ui.horizontal(|ui| {
            badge_pill(
                ui,
                &format!("{} local HGT tiles", st.local_hgt_count),
                None,
                palette,
            );
        });
        ui.add_space(SPACE_XS);
        if earth_view {
            self.terrain_download.ui(
                ui,
                self.camera,
                self.assets.as_ref(),
                &self.config,
                &mut self.downloader,
                palette,
            );
        } else {
            ui.label(
                egui::RichText::new(
                    "Switch to Earth 2D Map view to find regional 1″ terrain tiles for the current viewport.",
                )
                .small()
                .color(colors.text_muted),
            );
        }
    }

    fn astronomy_tab(&mut self, ui: &mut egui::Ui, palette: &AppPalette, colors: WorkbenchColors) {
        let busy = self.downloader.active.is_some();

        section_header(ui, "Sky & Star Catalog", palette);
        let sky_state = match &self.sky.assets {
            Some(assets) if assets.night.is_some() => PackRowState::Installed("Installed"),
            Some(_) => PackRowState::Action("Complete", !self.sky.is_loading() && !busy),
            None => PackRowState::Action("Download", !self.sky.is_loading() && !busy),
        };
        if render_pack_row(
            ui,
            "Sky & Earth Night Lighting",
            "Milky Way star map, solar ephemeris metadata, and Earth Black Marble night lights",
            &format!("~{:.0} MB", sky::PACK_BYTES as f64 / 1e6),
            sky_state,
            None,
            palette,
            colors,
        ) {
            self.downloader.start(DownloadPack::Sky, &self.config);
        }
        if let Some(error) = &self.sky.error {
            ui.colored_label(colors.warning, format!("Sky assets: {error}"));
        }

        ui.add_space(SPACE_XS);
        let star_installed = self
            .sky
            .assets
            .as_ref()
            .is_some_and(|assets| assets.star_catalog().is_some());
        let star_can_download = self.sky.assets.is_some() && !self.sky.is_loading() && !busy;
        let star_state = if star_installed {
            PackRowState::Installed("Installed")
        } else {
            PackRowState::Action("Download", star_can_download)
        };
        if render_pack_row(
            ui,
            "Constellations & Star Catalog",
            "Stellarium Modern constellation figures and HYG v4.1 star catalog",
            &format!("{:.2} MB", sky::catalog::DOWNLOAD_BYTES as f64 / 1e6),
            star_state,
            (!star_installed && self.sky.assets.is_none())
                .then_some("Sky & Earth Night Lighting must finish loading first."),
            palette,
            colors,
        ) {
            self.downloader
                .start(DownloadPack::StarCatalog, &self.config);
        }
        if let Some(assets) = &self.sky.assets
            && let Err(error) = &assets.catalog
        {
            ui.colored_label(colors.warning, format!("Star catalog: {error}"));
        }

        ui.add_space(SPACE_SM);
        section_header(ui, "Moon & Solar System", palette);
        let moon_state = if self.tiles.has_lunar_assets() {
            PackRowState::Installed("Installed")
        } else if self.tiles.inspecting_lunar_assets() {
            PackRowState::Status("Checking…")
        } else {
            PackRowState::Action("Download", !busy)
        };
        if render_pack_row(
            ui,
            "Moon Elevation (NASA LOLA)",
            "~118 m Lunar Reconnaissance Orbiter elevation grid for lunar terrain & relief",
            &format!("{:.2} GB", lunar_terrain::BYTES as f64 / 1_000_000_000.0),
            moon_state,
            None,
            palette,
            colors,
        ) {
            self.downloader
                .start(DownloadPack::MoonRelief, &self.config);
        }

        ui.add_space(SPACE_XS);
        let total_gb = solar_download_bytes() as f64 / 1_000_000_000.0;
        if render_pack_row(
            ui,
            "Complete Solar System Bundle",
            "Surface maps, orbital samples, Moon elevation, stars, and Earth night lighting. Installed files are reused.",
            &format!("{total_gb:.2} GB"),
            PackRowState::Action("Get all Solar System data", !busy),
            None,
            palette,
            colors,
        ) {
            self.downloader
                .start(DownloadPack::SolarSystem, &self.config);
        }

        if let Some(errors) = &self.downloader.solar_errors {
            ui.add_space(SPACE_XS);
            if errors.is_empty() {
                ui.colored_label(colors.success, "All Solar System data is installed.");
            } else {
                ui.collapsing(format!("Download issues ({})", errors.len()), |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(160.0)
                        .show(ui, |ui| {
                            for error in errors {
                                ui.colored_label(colors.warning, error);
                            }
                        });
                });
            }
        }
    }

    fn licenses_tab(&mut self, ui: &mut egui::Ui, palette: &AppPalette, colors: WorkbenchColors) {
        ui.horizontal(|ui| {
            Icon::Search.ui(ui, CONTROL_ICON_SIZE, colors.text_muted);
            let filter_label = ui.label(
                egui::RichText::new("Filter")
                    .size(SMALL_FONT_SIZE)
                    .color(colors.text_muted),
            );
            let input_width = (ui.available_width()
                - if self.license_filter.is_empty() {
                    0.0
                } else {
                    64.0
                })
            .max(120.0);
            ui.add_sized(
                [input_width, 24.0],
                egui::TextEdit::singleline(&mut self.license_filter)
                    .hint_text("Filter datasets, credits, or licenses…"),
            )
            .labelled_by(filter_label.id);
            if !self.license_filter.is_empty()
                && ui
                    .add(Secondary.button("Clear", palette).compact())
                    .clicked()
            {
                self.license_filter.clear();
            }
        });
        ui.add_space(SPACE_SM);

        let query = self.license_filter.trim().to_ascii_lowercase();
        let manifest = detail::manifest();

        let earth_entries: Vec<(&str, &str, &str, &str)> = vec![
            (
                "Natural Earth",
                "Natural Earth vector coastlines & shaded relief",
                "Public Domain",
                "https://www.naturalearthdata.com/",
            ),
            (
                "GSHHG",
                "Global Self-consistent, Hierarchical, High-resolution Geography",
                "LGPL v3",
                "https://www.soest.hawaii.edu/pwessel/gshhg/",
            ),
            (
                "GRWL",
                "Global River Widths from Landsat (Allen & Pavelsky)",
                "CC BY 4.0",
                "https://zenodo.org/records/1297434",
            ),
            (
                "HydroRIVERS",
                "HydroSHEDS global hydrographic river network",
                "Free for non-commercial / academic",
                "https://www.hydrosheds.org/products/hydrorivers",
            ),
            (
                "GEBCO",
                "General Bathymetric Chart of the Oceans 15″ grid",
                "Public Domain",
                "https://www.gebco.net/",
            ),
            (
                "Viewfinder Panoramas 1″ DEM",
                "Jonathan de Ferranti · ~30 m regional elevation",
                "Attribution",
                "https://viewfinderpanoramas.org/dem1d.html",
            ),
            (
                "Overture Maps Transportation",
                manifest.attribution.as_str(),
                "CDLA / ODbL",
                "https://docs.overturemaps.org/attribution/",
            ),
        ];

        let sky_entries: Vec<(&str, &str, &str, &str)> = vec![
            (
                "Stellarium Modern Figures",
                "Stellarium team · Modern constellation figures",
                "CC BY-SA 4.0",
                sky::catalog::STELLARIUM_CREDIT,
            ),
            (
                "HYG Star Catalog",
                "David Nash / Astronexus · HYG v4.1",
                "CC BY-SA 4.0",
                sky::catalog::HYG_CREDIT,
            ),
            (
                "Creative Commons BY-SA 4.0",
                "License text for Stellarium & HYG catalogs",
                "CC BY-SA 4.0",
                "https://creativecommons.org/licenses/by-sa/4.0/",
            ),
            (
                "JPL DE440 Planetary Ephemeris",
                "NASA Jet Propulsion Laboratory NAIF",
                "NASA Public",
                "https://naif.jpl.nasa.gov/pub/naif/generic_kernels/spk/planets/de440.bsp",
            ),
            (
                "NASA Deep Star Maps",
                "NASA Scientific Visualization Studio (4851)",
                "NASA Public",
                "https://svs.gsfc.nasa.gov/4851/",
            ),
            (
                "NASA Moon Albedo",
                "NASA Scientific Visualization Studio (4720)",
                "NASA Public",
                "https://svs.gsfc.nasa.gov/4720/",
            ),
            (
                "NASA ΔT Uncertainty",
                "NASA Goddard Eclipse Web Site",
                "NASA Public",
                "https://eclipse.gsfc.nasa.gov/SEcat5/uncertainty.html",
            ),
        ];

        let mut solar_entries: Vec<(String, String, &'static str, String)> =
            solar::assets::map_sources()
                .map(|(body, credit, source)| {
                    (
                        body.to_owned(),
                        credit.to_owned(),
                        "NASA / Public",
                        source.to_owned(),
                    )
                })
                .collect();
        solar_entries.push((
            "NASA LOLA Elevation".to_owned(),
            "Lunar Reconnaissance Orbiter · ~118 m elevation".to_owned(),
            "NASA Public",
            "https://pds-geosciences.wustl.edu/missions/lro/lola.htm".to_owned(),
        ));
        solar_entries.push((
            "JPL Horizons Orbital Data".to_owned(),
            "NASA Jet Propulsion Laboratory".to_owned(),
            "NASA Public",
            solar::assets::HORIZONS.to_owned(),
        ));

        let earth_filtered: Vec<_> = earth_entries
            .into_iter()
            .filter(|(t, c, l, u)| matches_license_query(&query, t, c, l, u))
            .collect();
        let sky_filtered: Vec<_> = sky_entries
            .into_iter()
            .filter(|(t, c, l, u)| matches_license_query(&query, t, c, l, u))
            .collect();
        let solar_filtered: Vec<_> = solar_entries
            .into_iter()
            .filter(|(t, c, l, u)| matches_license_query(&query, t, c, l, u))
            .collect();

        if earth_filtered.is_empty() && sky_filtered.is_empty() && solar_filtered.is_empty() {
            empty_state(
                ui,
                Icon::Search,
                "No matching sources",
                Some("Try another dataset name, author, or license keyword."),
                palette,
            );
            return;
        }

        if !earth_filtered.is_empty() {
            section_header(ui, "Earth Basemaps & Terrain", palette);
            for (title, credit, license, url) in earth_filtered {
                render_license_row(ui, title, credit, Some(license), url, palette, colors);
                ui.add_space(SPACE_XS);
            }
        }
        if !sky_filtered.is_empty() {
            section_header(ui, "Sky, Ephemeris & Star Catalog", palette);
            for (title, credit, license, url) in sky_filtered {
                render_license_row(ui, title, credit, Some(license), url, palette, colors);
                ui.add_space(SPACE_XS);
            }
        }
        if !solar_filtered.is_empty() {
            section_header(ui, "Planetary & Lunar Surface Maps", palette);
            for (title, credit, license, url) in &solar_filtered {
                render_license_row(ui, title, credit, Some(license), url, palette, colors);
                ui.add_space(SPACE_XS);
            }
        }
    }
}

enum PackRowState<'a> {
    Installed(&'a str),
    Status(&'a str),
    Action(&'a str, bool),
    WarningWithAction(&'a str, &'a str, bool),
}

#[expect(
    clippy::too_many_arguments,
    reason = "Pack card row keeps label, metadata, state, and theme palette explicit"
)]
fn render_pack_row(
    ui: &mut egui::Ui,
    title: &str,
    description: &str,
    size_label: &str,
    state: PackRowState<'_>,
    tooltip: Option<&str>,
    palette: &AppPalette,
    colors: WorkbenchColors,
) -> bool {
    let mut clicked = false;
    let resp = egui::Frame::NONE
        .fill(colors.recessed)
        .stroke(egui::Stroke::new(1.0_f32, colors.border_subtle))
        .corner_radius(egui::CornerRadius::from(CONTROL_CORNER_RADIUS))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    match state {
                        PackRowState::Installed(status) => {
                            ui.label(
                                egui::RichText::new(status)
                                    .size(SMALL_FONT_SIZE)
                                    .color(colors.success),
                            );
                            Icon::Check.ui(ui, 14.0, colors.success);
                        }
                        PackRowState::Status(status) => {
                            badge_pill(ui, status, None, palette);
                        }
                        PackRowState::Action(label, enabled) => {
                            if ui
                                .add_enabled(enabled, Secondary.button(label, palette).compact())
                                .clicked()
                            {
                                clicked = true;
                            }
                        }
                        PackRowState::WarningWithAction(badge, label, enabled) => {
                            if ui
                                .add_enabled(enabled, Secondary.button(label, palette).compact())
                                .clicked()
                            {
                                clicked = true;
                            }
                            badge_pill(ui, badge, Some(colors.warning), palette);
                        }
                    }
                    ui.label(
                        egui::RichText::new(size_label)
                            .size(SMALL_FONT_SIZE)
                            .monospace()
                            .color(colors.text_muted),
                    );
                    let text_width = ui.available_width().max(80.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(text_width, 0.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.label(
                                egui::RichText::new(title)
                                    .strong()
                                    .color(colors.text_primary),
                            );
                            ui.label(
                                egui::RichText::new(description)
                                    .size(SMALL_FONT_SIZE)
                                    .color(colors.text_muted),
                            );
                        },
                    );
                });
            });
        })
        .response;
    if let Some(tip) = tooltip {
        resp.on_hover_text(tip);
    }
    clicked
}

fn matches_license_query(query: &str, title: &str, credit: &str, license: &str, url: &str) -> bool {
    query.is_empty()
        || title.to_ascii_lowercase().contains(query)
        || credit.to_ascii_lowercase().contains(query)
        || license.to_ascii_lowercase().contains(query)
        || url.to_ascii_lowercase().contains(query)
}

fn render_license_row(
    ui: &mut egui::Ui,
    title: &str,
    credit: &str,
    license: Option<&str>,
    url: &str,
    palette: &AppPalette,
    colors: WorkbenchColors,
) {
    egui::Frame::NONE
        .fill(colors.recessed)
        .stroke(egui::Stroke::new(1.0_f32, colors.border_subtle))
        .corner_radius(egui::CornerRadius::from(CONTROL_CORNER_RADIUS))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.hyperlink_to("Source", url);
                    crate::icons::Icon::Link.ui(ui, 12.0, colors.accent);
                    if let Some(license) = license {
                        badge_pill(ui, license, None, palette);
                    }
                    let text_width = ui.available_width().max(80.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(text_width, 0.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.label(
                                egui::RichText::new(title)
                                    .strong()
                                    .color(colors.text_primary),
                            );
                            ui.label(
                                egui::RichText::new(credit)
                                    .size(SMALL_FONT_SIZE)
                                    .color(colors.text_muted),
                            );
                        },
                    );
                });
            });
        });
}
