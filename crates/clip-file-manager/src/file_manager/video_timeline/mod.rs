//! Visible-only timelines and one owned, muted hover player.
mod backend;
mod dispatch;
pub(super) mod selection;
use super::{filesystem::Entry, media::VideoMetadata, shelf::preview::FrameQueue};
use egui::{Context, TextureHandle};
use little_clip_core::{BackgroundJobs, ImageThumbnail, JobError};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, mpsc},
    time::Duration,
};

use super::preview_job::Task;
static TIMELINES: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::new(*dispatch::FILE_LIMIT, 4));

pub(super) struct Timeline {
    pub texture: TextureHandle,
    pub source: selection::Source,
}

pub(super) struct Ready {
    pub metadata: Arc<VideoMetadata>,
    pub texture: Option<TextureHandle>,
    pub error: Option<String>,
    pub refining: bool,
}
struct Cached {
    revision: u64,
    width: u32,
    value: Result<Ready, String>,
}
struct Pending {
    revision: u64,
    layout: StripLayout,
    task: Task<Result<backend::Rendered, String>>,
    inspected: mpsc::Receiver<Arc<VideoMetadata>>,
    progress: mpsc::Receiver<ImageThumbnail>,
}

/// Share the physical column calculation between the row and the worker.
/// The source aspect is known after inspection, before the poster is decoded.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct StripLayout {
    pub width: f32,
    pub height: f32,
    pub pixels_per_point: f32,
    pub decimation: u8,
}

impl StripLayout {
    pub fn poster_width(self, aspect: f32) -> f32 {
        (self.height * aspect).min((self.width - 1.0).max(0.0))
    }

    fn columns(self, aspect: f32) -> u32 {
        let pixels = (self.width - self.poster_width(aspect)) * self.pixels_per_point;
        (pixels.ceil() as u32)
            .div_ceil(u32::from(self.decimation.max(1)))
            .clamp(1, 16384)
    }
}
#[derive(Clone, PartialEq, Eq)]
struct FrameKey {
    path: PathBuf,
    revision: u64,
    time_ms: u64,
    width: u32,
}
impl FrameKey {
    fn same_file(&self, other: &Self) -> bool {
        self.path == other.path && self.revision == other.revision && self.width == other.width
    }
}
struct Hover {
    key: FrameKey,
    displayed: Option<selection::FrameCopy>,
}
#[derive(Default)]
pub(super) struct Previews {
    context: super::search::PreviewContext,
    ready: BTreeMap<PathBuf, Cached>,
    pending: BTreeMap<PathBuf, Pending>,
    hover: Option<Hover>,
    frame: Option<super::video_playback::Session>,
    pub(super) selection: Option<selection::Selection>,
    pub(super) copy_frame: Option<selection::FrameCopy>,
    pub(super) copy_clip: Option<selection::CopyKind>,
    pub subtitles_enabled: bool,
}
fn texture(ctx: &Context, name: String, image: ImageThumbnail) -> TextureHandle {
    ctx.load_texture(
        name,
        egui::ColorImage::from_rgba_premultiplied(
            [image.width as usize, image.height as usize],
            &image.premultiplied_rgba,
        ),
        egui::TextureOptions::LINEAR,
    )
}
impl Previews {
    #[cfg(feature = "docs")]
    pub(super) fn benchmark_busy(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn set_context(&mut self, context: &super::search::PreviewContext) {
        if self.context.replace(context) {
            self.clear();
        }
    }

    pub fn clear(&mut self) {
        self.ready.clear();
        self.pending.clear();
        self.selection = None;
        self.clear_hover();
    }
    pub fn clear_hover(&mut self) {
        self.hover = None;
        self.frame = None;
    }
    pub fn retain_for_viewer(&mut self, path: Option<&Path>) {
        // Keep the visible player's render, including a job with no texture yet.
        self.ready
            .retain(|source, _| Some(source.as_path()) == path);
        self.pending
            .retain(|source, _| Some(source.as_path()) == path);
        self.selection = None;
        self.clear_hover();
    }
    pub fn finish_frame(
        &mut self,
        entries: &[(&Entry, Option<StripLayout>)],
        hovered: bool,
        ctx: &Context,
    ) {
        let keys: BTreeMap<_, _> = entries
            .iter()
            .map(|(entry, _)| (&entry.path, entry.revision))
            .collect();
        self.ready
            .retain(|path, value| keys.get(path) == Some(&value.revision));
        self.pending
            .retain(|path, value| keys.get(path) == Some(&value.revision));
        if self.selection.as_ref().is_some_and(|selection| {
            keys.get(&selection.clip.source.path) != Some(&selection.revision)
        }) {
            self.selection = None;
        }
        // Keep the pixels from the last painted hover through a secondary press.
        let keep_hover = hovered || ctx.input(|input| input.pointer.secondary_down());
        if !keep_hover
            || self
                .hover
                .as_ref()
                .is_some_and(|h| keys.get(&h.key.path) != Some(&h.key.revision))
        {
            self.clear_hover();
        }
        // Posters have already been queued. Only now is the visible decoder
        // budget known, including on the first frame after navigation.
        let peers = keys.len().clamp(1, *dispatch::FILE_LIMIT);
        let mut requests = self.timeline_requests(entries);
        for (entry, layout) in requests.drain_free(self.pending.len()) {
            if self.pending.len() >= peers {
                break;
            }
            if !self.pending.contains_key(&entry.path) {
                self.request(entry, layout, peers);
            }
        }
    }

    // Cancel mismatched resolutions before admission. A previous texture can
    // stay on screen during a resize, while metadata alone leaves a strip blank.
    fn timeline_requests<'a>(
        &mut self,
        entries: &[(&'a Entry, Option<StripLayout>)],
    ) -> FrameQueue<(&'a Entry, StripLayout), { dispatch::MAX_FILES }> {
        let mut requests = FrameQueue::default();
        for &(entry, layout) in entries {
            let Some(layout) = layout else { continue };
            if self
                .pending
                .get(&entry.path)
                .is_some_and(|p| p.layout == layout)
            {
                continue;
            }
            self.pending.remove(&entry.path);
            let first = match self.ready.get(&entry.path) {
                None => true,
                Some(cached) => {
                    let Ok(ready) = &cached.value else { continue };
                    if cached.width >= layout.columns(ready.metadata.display_aspect) {
                        continue;
                    }
                    ready.texture.is_none()
                }
            };
            requests.offer(first, || (entry, layout));
        }
        requests
    }

    fn request(&mut self, entry: &Entry, layout: StripLayout, peers: usize) {
        let path = entry.path.clone();
        let revision = entry.revision;
        let context = self.context.clone();
        let (inspected, metadata) = mpsc::sync_channel(1);
        let (progress, images) = mpsc::sync_channel(1);
        self.pending.insert(
            entry.path.clone(),
            Pending {
                revision,
                layout,
                inspected: metadata,
                progress: images,
                task: Task::start(&TIMELINES, Duration::from_secs(370), move |token| {
                    backend::load(
                        &path,
                        revision,
                        layout,
                        peers,
                        token,
                        inspected,
                        backend::Progress {
                            sender: progress,
                            context: &context,
                            path: &path,
                            cancel: token,
                        },
                    )
                }),
            },
        );
    }
    pub fn get(&self, entry: &Entry) -> Option<&Result<Ready, String>> {
        self.ready
            .get(&entry.path)
            .filter(|cached| cached.revision == entry.revision)
            .map(|cached| &cached.value)
    }
    pub fn timeline(&self, path: &Path) -> Option<Timeline> {
        let ready = self.ready.get(path)?.value.as_ref().ok()?;
        Some(Timeline {
            texture: ready.texture.clone()?,
            source: selection::Source {
                path: path.to_path_buf(),
                metadata: ready.metadata.clone(),
                context: self.context.clone(),
            },
        })
    }

    pub fn poll(&mut self, ctx: &Context) {
        // Metadata arrives before the strip so large-file scrubbing can start immediately.
        for (path, pending) in &self.pending {
            if let Ok(metadata) = pending.inspected.try_recv() {
                self.ready.entry(path.clone()).or_insert(Cached {
                    revision: pending.revision,
                    width: 0,
                    value: Ok(Ready {
                        metadata,
                        texture: None,
                        error: None,
                        refining: true,
                    }),
                });
                ctx.request_repaint();
            }
        }
        for (path, pending) in &self.pending {
            if let Ok(image) = pending.progress.try_recv()
                && let Some(Ok(ready)) = self.ready.get_mut(path).map(|cached| &mut cached.value)
            {
                ready.refining = true;
                if let Some(texture) = &mut ready.texture {
                    let pixels = egui::ColorImage::from_rgba_premultiplied(
                        [image.width as usize, image.height as usize],
                        &image.premultiplied_rgba,
                    );
                    texture.set(pixels, egui::TextureOptions::LINEAR);
                } else {
                    ready.texture = Some(texture(
                        ctx,
                        format!("video_timeline:{}", path.display()),
                        image,
                    ));
                }
                ctx.request_repaint();
            }
        }
        let done: Vec<_> = self
            .pending
            .iter()
            .filter_map(|(path, job)| job.task.poll().map(|result| (path.clone(), result)))
            .collect();
        for (path, result) in done {
            let pending = self.pending.remove(&path).unwrap();
            if matches!(result, Err(JobError::QueueFull)) {
                continue;
            }
            let value = result
                .map_err(|e| e.to_string())
                .and_then(|r| r)
                .map(|rendered| {
                    let (image, error) = match rendered.timeline {
                        Ok(image) => (Some(image), None),
                        Err(error) => (None, Some(error)),
                    };
                    Ready {
                        metadata: rendered.metadata,
                        texture: image.map(|image| {
                            texture(ctx, format!("video_timeline:{}", path.display()), image)
                        }),
                        error,
                        refining: false,
                    }
                });
            self.ready.insert(
                path,
                Cached {
                    revision: pending.revision,
                    width: value.as_ref().map_or(0, |ready| {
                        pending.layout.columns(ready.metadata.display_aspect)
                    }),
                    value,
                },
            );
            ctx.request_repaint();
        }
        self.poll_frame(ctx);
        if let Some(selection) = &mut self.selection {
            selection.poll(ctx);
        }
        if !self.pending.is_empty() || self.frame.is_some() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
    pub fn hover(
        &mut self,
        ctx: &Context,
        entry: &Entry,
        metadata: Arc<VideoMetadata>,
        time_ms: u64,
    ) {
        let key = FrameKey {
            path: entry.path.clone(),
            revision: entry.revision,
            time_ms: time_ms / 50 * 50,
            width: (320.0 * ctx.pixels_per_point().clamp(1.0, 2.0)).ceil() as u32,
        };
        let same = self.hover.as_ref().is_some_and(|h| h.key.same_file(&key));
        if !same {
            self.clear_hover();
            self.frame = Some(super::video_playback::Session::new(
                &metadata,
                super::video_playback::Span::From(key.time_ms),
                super::video_playback::AudioMode::Silent,
                key.width,
                ctx.clone(),
                self.context.clone(),
                little_clip_core::media_backend::playback::Options {
                    subtitles_enabled: self.subtitles_enabled,
                    ..Default::default()
                },
            ));
        } else if self
            .hover
            .as_ref()
            .is_some_and(|hover| hover.key.time_ms != key.time_ms)
            && let Some(player) = &mut self.frame
        {
            player.seek(key.time_ms);
        }
        if let Some(hover) = &mut self.hover {
            hover.key = key;
        } else {
            self.hover = Some(Hover {
                key,
                displayed: None,
            });
        }
    }
    fn poll_frame(&mut self, ctx: &Context) {
        if let Some(player) = &mut self.frame {
            player.poll(ctx);
        }
    }
    pub fn source(&self, entry: &Entry, metadata: Arc<VideoMetadata>) -> selection::Source {
        selection::Source {
            path: entry.path.clone(),
            metadata,
            context: self.context.clone(),
        }
    }

    pub fn displayed_frame(&self, entry: &Entry, time_ms: u64) -> Option<selection::FrameCopy> {
        let hover = self.hover.as_ref()?;
        if hover.key.path == entry.path
            && hover.key.revision == entry.revision
            && hover.key.time_ms == time_ms / 50 * 50
        {
            hover.displayed.clone()
        } else {
            None
        }
    }

    pub fn hover_ui(&mut self, ui: &mut egui::Ui) {
        if let (Some(hover), Some(player)) = (&mut self.hover, &self.frame) {
            ui.label(format!(
                "From {:.2} s · {:.2} s",
                hover.key.time_ms as f64 / 1000.0,
                player.frame_position_ms.unwrap_or(player.position_ms) as f64 / 1000.0
            ));
            if let Some(texture) = &player.texture {
                let image = texture.resolution_vec2();
                let scale = (320.0 / image.x).min(240.0 / image.y).min(1.0);
                ui.image((texture.id(), image * scale));
                if let (Some(pixels), Some(time)) = (&player.image, player.frame_position_ms) {
                    hover.displayed = Some(selection::FrameCopy::Displayed(pixels.clone(), time));
                }
            } else if player.error.is_none() {
                ui.spinner();
                ui.label("Opening preview…");
            }
            if let Some(error) = &player.error {
                ui.label(error);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_source::FileSource;
    use std::sync::atomic::Ordering;

    #[test]
    fn columns_follow_the_painted_poster_physical_scale_and_decimation() {
        let mut layout = StripLayout {
            width: 818.0,
            height: 90.0,
            pixels_per_point: 1.5,
            decimation: 2,
        };
        assert_eq!(layout.columns(16.0 / 9.0), 494);
        assert_eq!(layout.columns(9.0 / 16.0), 576);
        layout.width = 0.0;
        assert_eq!(layout.columns(1.0), 1);
        layout.width = 100_000.0;
        assert_eq!(layout.columns(1.0), 16_384);
    }
    fn metadata(path: &Path) -> Arc<VideoMetadata> {
        Arc::new(VideoMetadata {
            source: FileSource::capture(path).unwrap(),
            dimensions: (640, 360),
            display_aspect: 16.0 / 9.0,
            duration_ms: 1000,
            stream: 0,
            codec: "h264".into(),
            size_bytes: 0,
            frame_interval_ms: 33,
            frame_rate: None,
            description: String::new(),
            audio_description: String::new(),
            audio_tracks: 0,
        })
    }

    #[test]
    fn empty_timelines_and_metadata_precede_resize_work() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.mp4", "b.mp4", "c.mp4"] {
            std::fs::write(dir.path().join(name), b"").unwrap();
        }
        let entries = crate::file_manager::filesystem::read_directory(dir.path(), &false.into())
            .unwrap()
            .entries;
        let ctx = Context::default();
        let mut previews = Previews::default();
        let layout = StripLayout {
            width: 512.,
            height: 90.,
            pixels_per_point: 1.,
            decimation: 1,
        };
        for (i, entry) in entries.iter().take(2).enumerate() {
            previews.ready.insert(
                entry.path.clone(),
                Cached {
                    revision: entry.revision,
                    width: if i == 0 { 64 } else { 0 },
                    value: Ok(Ready {
                        metadata: metadata(&entry.path),
                        texture: (i == 0).then(|| {
                            ctx.load_texture(
                                "old",
                                egui::ColorImage::filled([1, 1], egui::Color32::WHITE),
                                Default::default(),
                            )
                        }),
                        error: None,
                        refining: false,
                    }),
                },
            );
        }
        let entries = entries
            .iter()
            .map(|entry| (entry, Some(layout)))
            .collect::<Vec<_>>();
        let mut jobs = previews.timeline_requests(&entries);
        let scheduled = jobs
            .drain_free(0)
            .map(|(entry, _)| entry.name.clone())
            .collect::<Vec<_>>();
        assert_eq!(scheduled, ["b.mp4", "c.mp4", "a.mp4"]);
    }

    #[test]
    fn partial_textures_update_before_completion_and_retire_with_the_job() {
        let source = tempfile::NamedTempFile::new().unwrap();
        let path = source.path().to_path_buf();
        let metadata = metadata(&path);
        let pool = BackgroundJobs::new(1, 1);
        let (gate, wait) = mpsc::sync_channel::<()>(1);
        let task = Task::start(&pool, Duration::from_secs(5), move |_| {
            let _ = wait.recv_timeout(Duration::from_secs(5));
            Err("test complete".to_owned())
        });
        let cancelled = task.token.clone();
        let (inspected, inspection) = mpsc::sync_channel(1);
        let (updates, progress) = mpsc::sync_channel(1);
        let mut previews = Previews::default();
        previews.pending.insert(
            path.clone(),
            Pending {
                revision: 1,
                layout: StripLayout {
                    width: 2.0,
                    height: 0.0,
                    pixels_per_point: 1.0,
                    decimation: 1,
                },
                task,
                inspected: inspection,
                progress,
            },
        );
        let ctx = Context::default();
        previews.retain_for_viewer(Some(&path));
        assert!(!cancelled.load(Ordering::Relaxed));
        inspected.send(metadata).unwrap();
        let image = || ImageThumbnail {
            width: 2,
            height: 64,
            premultiplied_rgba: [12, 64, 192, 255].repeat(2 * 64),
        };
        updates.send(image()).unwrap();
        previews.poll(&ctx);
        let first = previews.ready[&path]
            .value
            .as_ref()
            .unwrap()
            .texture
            .as_ref()
            .unwrap()
            .id();
        assert!(previews.pending.contains_key(&path));
        assert_eq!(previews.ready[&path].width, 0);
        previews.retain_for_viewer(Some(&path));
        updates.send(image()).unwrap();
        previews.poll(&ctx);
        let texture = previews.ready[&path]
            .value
            .as_ref()
            .unwrap()
            .texture
            .as_ref()
            .unwrap();
        assert_eq!(texture.id(), first);
        assert_eq!(texture.resolution(), [2, 64]);
        previews.finish_frame(&[], false, &ctx);
        assert!(previews.ready.is_empty());
        assert!(previews.pending.is_empty());
        assert!(cancelled.load(Ordering::Relaxed));
        assert!(updates.try_send(image()).is_err());
        drop(gate);
    }
}
