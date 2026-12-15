//! Optional regional terrain download planning and its explicit size review.
use crate::file_manager::geography_downloader::{
    AssetDownloader, asset_workers,
    viewfinder::{self, Plan},
};
use crate::ui_appearance::WorkbenchColors;
use clip_ui::buttons::ButtonRole::{Primary, Secondary};
use clip_ui::ui_ext::{
    CONTROL_CORNER_RADIUS, CONTROL_HEIGHT, CONTROL_ICON_SIZE, LOADING_SHOW_DELAY_SECS,
    SMALL_FONT_SIZE, SPACE_XS, debounced_busy,
};
use little_clip_core::{
    config::AppConfig,
    geography::basemap::{BasemapAssets, GlobeCamera},
    jobs::task::Task,
    palette::AppPalette,
};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Regional {
    pub viewport: [f32; 2],
    job: Option<Task<Result<Plan, String>>>,
    plan: Option<Plan>,
    error: Option<String>,
    coverage: Option<([i32; 4], Coverage)>,
}

enum Coverage {
    Checking(Task<bool>),
    Checked(bool),
}

impl Regional {
    pub fn invalidate_coverage(&mut self) {
        self.coverage = None;
    }

    fn coverage(
        &mut self,
        ui: &egui::Ui,
        assets: Option<&Arc<BasemapAssets>>,
        [west, south, east, north]: [f64; 4],
    ) -> Option<bool> {
        let Some(assets) = assets else {
            return Some(false);
        };
        let cells = [
            west.floor() as i32,
            south.floor() as i32,
            east.ceil() as i32,
            north.ceil() as i32,
        ];
        if self.coverage.as_ref().is_none_or(|(key, _)| *key != cells) {
            let assets = assets.clone();
            let job = Task::start(
                asset_workers(),
                std::time::Duration::from_secs(20),
                move |cancel| assets.has_local_1_arcsecond_coverage(cells, cancel),
            );
            self.coverage = Some((cells, Coverage::Checking(job)));
        }
        let (_, state) = self.coverage.as_mut()?;
        if let Coverage::Checking(job) = state {
            if let Some(result) = job.poll() {
                *state = Coverage::Checked(result.unwrap_or(false));
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(80));
            }
        }
        match *state {
            Coverage::Checked(covered) => Some(covered),
            Coverage::Checking(_) => None,
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        camera: GlobeCamera,
        assets: Option<&Arc<BasemapAssets>>,
        config: &AppConfig,
        downloader: &mut AssetDownloader,
        palette: &AppPalette,
    ) {
        let colors = WorkbenchColors::from_palette(palette);
        if let Some(job) = &self.job {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(80));
            if let Some(result) = job.poll() {
                self.job = None;
                match result {
                    Ok(Ok(plan)) => self.plan = Some(plan),
                    Ok(Err(error)) => self.error = Some(error),
                    Err(error) => self.error = Some(format!("Terrain planning failed: {error:?}")),
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.hyperlink_to(
                "Viewfinder 1″ terrain (about 30 m)",
                "https://viewfinderpanoramas.org/dem1d.html",
            );
        });
        ui.add_space(SPACE_XS);
        let region = bounds(camera, self.viewport).filter(|b| viewfinder::region_fits(*b));
        let coverage = if let Some(bounds) = region {
            Some(self.coverage(ui, assets, bounds))
        } else {
            self.invalidate_coverage();
            None
        };
        let planning = self.job.is_some();
        let coverage_checking = matches!(coverage, Some(None));
        let show_planning = debounced_busy(
            ui.ctx(),
            ui.scope_id().with("terrain-plan-busy"),
            planning,
            LOADING_SHOW_DELAY_SECS,
        );
        let show_checking = debounced_busy(
            ui.ctx(),
            ui.scope_id().with("terrain-coverage-busy"),
            !planning && coverage_checking,
            LOADING_SHOW_DELAY_SECS,
        );
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), CONTROL_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_height(CONTROL_HEIGHT);
                if planning {
                    if show_planning {
                        ui.add(egui::Spinner::new().size(CONTROL_ICON_SIZE));
                        ui.label(
                            egui::RichText::new("Checking Viewfinder coverage and archive sizes…")
                                .small()
                                .color(colors.text_muted),
                        );
                    }
                    return;
                }
                match (region, coverage) {
                    (Some(bounds), Some(Some(true))) => {
                        let _ = bounds;
                        ui.colored_label(
                            colors.success,
                            "1″ terrain is already installed for this view.",
                        );
                    }
                    (Some(bounds), Some(Some(false))) => {
                        if ui
                            .add(
                                Secondary
                                    .button("Find 1″ terrain downloads for this view…", palette)
                                    .compact(),
                            )
                            .clicked()
                        {
                            self.plan = None;
                            self.error = None;
                            let config = config.clone();
                            self.job = Some(Task::start(
                                asset_workers(),
                                std::time::Duration::from_secs(180),
                                move |cancel| viewfinder::plan(&config, bounds, cancel),
                            ));
                        }
                    }
                    (Some(_), Some(None)) => {
                        if show_checking {
                            ui.add(egui::Spinner::new().size(CONTROL_ICON_SIZE));
                            ui.label(
                                egui::RichText::new("Checking installed 1″ terrain…")
                                    .small()
                                    .color(colors.text_muted),
                            );
                        }
                    }
                    _ => {
                        ui.label(
                            egui::RichText::new(
                                "Zoom in on a region in 2D Map to find 1″ terrain downloads.",
                            )
                            .small()
                            .color(colors.text_muted),
                        );
                    }
                }
            },
        );
        let mut start_download = None;
        if let Some(plan) = &self.plan {
            ui.add_space(SPACE_XS);
            let count = plan.archives.len();
            egui::Frame::NONE
                .fill(colors.recessed)
                .stroke(egui::Stroke::new(1.0_f32, colors.border_subtle))
                .corner_radius(egui::CornerRadius::from(CONTROL_CORNER_RADIUS))
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    if count == 0 {
                        ui.label(format!(
                            "Viewfinder archives for the estimated region are already installed ({}).",
                            plan.already_installed
                        ));
                    } else {
                        ui.strong(format!(
                            "{count} archives · {} download · {} uncompressed · up to {} peak",
                            bytes(plan.download_bytes),
                            bytes(plan.installed_bytes),
                            bytes(plan.peak_bytes)
                        ));
                        ui.label(
                            egui::RichText::new(
                                "Terrain is stored compressed; disk estimates use its uncompressed upper bound. Archives include surrounding terrain beyond the current view.",
                            )
                            .size(SMALL_FONT_SIZE)
                            .color(colors.text_muted),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "Archives: {}",
                                plan.archives
                                    .iter()
                                    .map(|a| a.name.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ))
                            .size(SMALL_FONT_SIZE)
                            .color(colors.text_secondary),
                        );
                        let remaining = plan.free_bytes;
                        let allowed = plan.peak_bytes <= remaining;
                        if !allowed {
                            ui.colored_label(
                                colors.warning,
                                format!(
                                    "This estimate exceeds the {} available on the geography filesystem.",
                                    bytes(remaining)
                                ),
                            );
                        }
                        ui.add_space(SPACE_XS);
                        if ui
                            .add_enabled(
                                allowed && downloader.active.is_none(),
                                Primary
                                    .button(
                                        format!(
                                            "Download {} of 1″ terrain",
                                            bytes(plan.download_bytes)
                                        ),
                                        palette,
                                    )
                                    .compact(),
                            )
                            .clicked()
                        {
                            start_download = Some(plan.clone());
                        }
                    }
                });
        }
        if let Some(plan) = start_download {
            downloader.start_viewfinder(config, plan);
            self.plan = None;
        }
        if let Some(error) = &self.error {
            ui.add_space(SPACE_XS);
            ui.colored_label(colors.warning, error);
        }
    }
}
fn bytes(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.2} GB", n as f64 / 1e9)
    } else {
        format!("{:.1} MB", n as f64 / 1e6)
    }
}
fn bounds(mut camera: GlobeCamera, size: [f32; 2]) -> Option<[f64; 4]> {
    if camera.globe_blend() > 0.0 || size.iter().any(|v| *v <= 0.0) {
        return None;
    }
    camera.constrain_view(size[0], size[1]);
    let scale = camera.scale_px(size[0], size[1]);
    let half_lat = (size[1] as f64 / (2.0 * scale)).to_degrees();
    let half_lon = (size[0] as f64
        / (2.0 * scale * camera.center_lat.to_radians().cos().abs().max(0.25)))
    .to_degrees();
    Some([
        camera.center_lon - half_lon,
        (camera.center_lat - half_lat).max(-90.0),
        camera.center_lon + half_lon,
        (camera.center_lat + half_lat).min(90.0),
    ])
}
