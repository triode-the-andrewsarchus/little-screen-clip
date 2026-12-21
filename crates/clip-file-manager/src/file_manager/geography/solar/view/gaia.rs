use super::world::Backdrop;
use crate::file_manager::geography_downloader::gaia::{Progress, download_tiles};
use clip_geography::sky::{
    catalog::Star,
    gaia::{self, Source, Tile},
};
use egui::{self, Pos2, Rect};
use little_clip_core::{
    BackgroundJobs,
    jobs::{Pool, task::Task},
};
use std::{
    path::PathBuf,
    sync::{Arc, LazyLock},
    time::Duration,
};

#[derive(Default)]
pub(super) struct State {
    root: PathBuf,
    tiles: Vec<Tile>,
    disk_budget: u64,
    read: Option<Task<Frame>>,
    download: Option<Task<Result<usize, String>>>,
    progress: Arc<Progress>,
    total: usize,
    pub(super) frame: Option<Frame>,
    message: Option<String>,
}

#[derive(Clone)]
pub(super) struct Frame {
    tiles: usize,
    sources: Arc<[Source]>,
    vertices: Arc<[[f32; 8]]>,
}

impl State {
    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    pub fn configure(&mut self, root: &std::path::Path, disk_budget: u64) {
        if self.root != root {
            *self = Self {
                root: root.to_owned(),
                ..Default::default()
            };
        }
        self.disk_budget = disk_budget;
    }

    pub fn poll(&mut self, ctx: &egui::Context, backdrop: &Backdrop) {
        if self.root.as_os_str().is_empty() {
            return;
        }
        if let Some(result) = self.download.as_ref().and_then(Task::poll) {
            self.download = None;
            self.message = Some(match result {
                Ok(Ok(count)) => format!("{count} Gaia tiles available offline"),
                Ok(Err(error)) => error,
                Err(error) => format!("{error:?}"),
            });
            // Some tiles may have been installed before a later request failed.
            self.tiles.clear();
        }
        let direction = backdrop.inertial_axes()[2].map(|v| -v);
        let tiles = Tile::for_view(direction, backdrop.fov[0].hypot(backdrop.fov[1]));
        if tiles != self.tiles {
            if !tiles
                .iter()
                .any(|tile| self.tiles.binary_search(tile).is_ok())
            {
                self.frame = None;
            }
            self.tiles = tiles.clone();
            self.read = None;
            if !tiles.is_empty() {
                let root = self.root.clone();
                let assets = backdrop.assets.clone();
                self.read = Some(Task::start(
                    &super::STAR_JOBS,
                    Duration::from_secs(15),
                    move |cancel| {
                        let members = assets
                            .as_ref()
                            .and_then(|a| a.star_catalog())
                            .map(|c| &c.deep.member_ids);
                        let mut sources = Vec::new();
                        let mut tiles_loaded = 0;
                        for tile in tiles {
                            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                                break;
                            }
                            if let Ok(data) = gaia::load(&root, tile) {
                                tiles_loaded += 1;
                                sources.extend(data.into_iter().filter(|s| {
                                    !members.is_some_and(|ids| ids.contains(&s.source_id))
                                }));
                            }
                        }
                        sources.sort_unstable_by(|a, b| {
                            a.phot_g_mean_mag.total_cmp(&b.phot_g_mean_mag)
                        });
                        sources.truncate(super::gpu::MAX_GAIA_POINTS);
                        let vertices = sources
                            .iter()
                            .map(|source| source.render_vertex())
                            .collect();
                        Frame {
                            tiles: tiles_loaded,
                            sources: sources.into(),
                            vertices,
                        }
                    },
                ));
            }
        }
        if let Some(result) = self.read.as_ref().and_then(Task::poll) {
            self.read = None;
            self.frame = result.ok();
        }
        if self.read.is_some() || self.download.is_some() {
            ctx.request_repaint_after(Duration::from_millis(60));
        }
    }

    pub fn menu(&mut self, ui: &mut egui::Ui) {
        if self.download.is_some() {
            let (done, requesting, rate) = self.progress.snapshot();
            ui.add(
                egui::ProgressBar::new(done as f32 / self.total as f32)
                    .text(format!("{done} / {} Gaia tiles", self.total)),
            );
            if requesting == 0 {
                ui.small("Checking cached Gaia tiles…");
            } else {
                let mut status = format!("Batch size {requesting}");
                if rate > 0. {
                    status.push_str(&format!(" · last batch {rate:.2} tiles/s"));
                }
                ui.small(status);
            }
            if ui.button("Cancel Gaia download").clicked()
                && let Some(task) = &self.download
            {
                task.token.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        } else {
            if self.tiles.is_empty() {
                ui.small("Ctrl-scroll to zoom the sky and reveal regional Gaia downloads.");
            } else if ui.button("Download Gaia tiles for this view").clicked() {
                self.start(self.tiles.clone());
            }
            ui.collapsing("All-sky Gaia downloads", |ui|{
                ui.small("Large optional transfers. These can take days and may exceed the configured disk budget. Resume by selecting the same band again. Completed tiles are reused. Busy servers are retried automatically. Isolated failures are revisited at the end.");
                for (depth,label) in [(Tile::BRIGHT,"G ≤ 15 · 12,288 tiles"),(Tile::DEEP,"15 < G ≤ 19 · 196,608 tiles")]{
                    if ui.button(format!("Download {label}")).clicked(){
                        self.start((0..12_u64<<(2*depth)).filter_map(|p|Tile::new(depth,p)).collect());
                    }
                }
            });
        }
        if let Some(message) = &self.message {
            ui.label(message);
        }
        if let Some(frame) = &self.frame {
            ui.small(format!(
                "Gaia DR3 · {} of {} visible tiles cached",
                frame.tiles,
                self.tiles.len()
            ));
        }
    }

    fn start(&mut self, tiles: Vec<Tile>) {
        self.message = None;
        let root = self.root.clone();
        let budget = self.disk_budget;
        self.total = tiles.len();
        self.progress = Default::default();
        let progress = self.progress.clone();
        // An all-sky job may last days. Leave the single asset reader
        // available for inventories and globe textures throughout.
        static TRANSFERS: LazyLock<BackgroundJobs> =
            LazyLock::new(|| BackgroundJobs::shared(Pool::Storage, 1, 1));
        self.download = Some(Task::start_unbounded(&TRANSFERS, move |cancel| {
            download_tiles(&root, &tiles, budget, cancel, &progress)
        }));
    }

    pub fn vertices(&self) -> Option<Arc<[[f32; 8]]>> {
        self.frame
            .as_ref()
            .filter(|frame| !frame.vertices.is_empty())
            .map(|frame| Arc::clone(&frame.vertices))
    }

    pub fn sources(&self) -> Option<Arc<[Source]>> {
        self.frame.as_ref().map(|frame| Arc::clone(&frame.sources))
    }
}

impl Frame {
    pub fn pick(&self, backdrop: &Backdrop, rect: Rect, pointer: Pos2) -> Option<(Star, f32)> {
        let view = backdrop.star_view(rect);
        self.sources
            .iter()
            .zip(self.vertices.iter())
            .filter_map(|(source, &[x, y, z, d, _, _, _, _])| {
                let direction = super::gpu::star_direction(
                    [x, y, z],
                    (d > 0.0).then_some(d),
                    backdrop.star_eye,
                );
                let point = rect.center() + view.offset(direction)?;
                let distance = pointer.distance_sq(point);
                if distance > 25.0 || !rect.contains(point) {
                    return None;
                }
                let range_squared = direction.into_iter().map(|v| v * v).sum::<f32>();
                let signal = 10_f32.powf(-0.4 * source.phot_g_mean_mag) * backdrop.star_exposure()
                    / range_squared.max(0.001);
                (signal >= 0.0006).then_some((source, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(source, distance)| (source.star(), distance))
    }
}
