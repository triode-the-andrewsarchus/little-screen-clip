//! Session-local textures backed by the gallery thumbnail cache. Only this
//! session's tasks can publish to it. Dropping the viewer cancels pending work.
mod budget;
mod detail;
use super::*;
#[cfg(test)]
pub(super) use budget::Capacity;
use little_clip_core::file_source::{FileSource, ReadCheck};
use little_clip_core::{
    BackgroundJobs, ImageThumbnail,
    gallery_image::thumbnail,
    jobs::{Pool, task::Task},
    kernel_interface, media_backend,
};
use std::{
    collections::HashSet,
    fs::File,
    os::{
        fd::AsRawFd,
        unix::fs::{FileExt, MetadataExt},
    },
    path::PathBuf,
    sync::{LazyLock, atomic::AtomicU64},
    time::Duration,
};

// The resident overview survives panning. The separate detail layer refines
// visible tiles for the physical viewport without discarding the overview.
const INPUT_BYTES: u64 = 512 * 1024 * 1024;
const NOTE_BYTES: u64 = 2 * 1024 * 1024;
const IN_FLIGHT: usize = 8;
const SAMPLER: egui::TextureOptions =
    egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
static RASTERS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(Pool::Render, 3, IN_FLIGHT));
static VIDEOS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(Pool::External, 1, IN_FLIGHT));

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Image,
    Video,
    Note,
}

impl Kind {
    fn of(name: &str) -> Option<Self> {
        let path = Path::new(name);
        if path.components().any(|c| match c {
            std::path::Component::CurDir => false,
            std::path::Component::Normal(s) => s.as_encoded_bytes().starts_with(b"."),
            _ => true,
        }) {
            return None;
        }
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" | "png" | "gif" | "webp" => Some(Self::Image),
            "mp4" | "m4v" | "webm" | "mov" => Some(Self::Video),
            "md" | "txt" => Some(Self::Note),
            _ => None,
        }
    }
}

struct Sources {
    root: DocumentResources,
    remaining: AtomicU64,
    remaining_notes: AtomicU64,
    edge: u32,
}

enum Preview {
    Image(ColorImage, Option<FileSource>),
    Note(String),
}

impl Sources {
    fn admit(&self, name: &str, kind: Kind) -> Option<File> {
        let file = self.root.open_reference(name).ok()?;
        let size = file.metadata().ok()?.len();
        let (budget, limit) = if kind == Kind::Note {
            (&self.remaining_notes, 64 * 1024)
        } else {
            (&self.remaining, 64 * 1024 * 1024)
        };
        if size > limit {
            return None;
        }
        budget
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_sub(size)
            })
            .ok()?;
        Some(file)
    }

    fn load(&self, name: &str, kind: Kind, cancel: &AtomicBool) -> Option<Preview> {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let file = self.admit(name, kind)?;
        let (pixels, source) = match kind {
            Kind::Note => {
                let held = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
                let data = crate::file_source::read_file_snapshot(&held, 64 * 1024).ok()?;
                return String::from_utf8(data).ok().map(Preview::Note);
            }
            Kind::Video => (poster(file, self.edge.min(384), cancel)?, None),
            Kind::Image => {
                let source = FileSource::capture_file(&file).ok()?;
                let mut head = [0; 32];
                let n = file.read_at(&mut head, 0).ok()?;
                use image::ImageFormat::{Gif, Jpeg, Png, WebP};
                if !matches!(image::guess_format(&head[..n]), Ok(Png | Jpeg | Gif | WebP)) {
                    return None;
                }
                let pixels = raster(&file, &source, self.edge, cancel)?;
                // The gallery never upscales. An undersized result already
                // contains all available pixels.
                let can_refine = pixels.width.max(pixels.height) == self.edge;
                (pixels, can_refine.then_some(source))
            }
        };
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        Some(Preview::Image(color_image(pixels, self.edge)?, source))
    }
}

// Hold the document-confined input through the complete cache lookup and
// decode. A replacement between overview and zoom must fail the source check.
fn raster(
    file: &File,
    source: &FileSource,
    edge: u32,
    cancel: &AtomicBool,
) -> Option<ImageThumbnail> {
    let held = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
    thumbnail::load_checked(&held, edge, 1, Some(source), &ReadCheck::default(), cancel)
}

fn color_image(pixels: ImageThumbnail, edge: u32) -> Option<ColorImage> {
    if pixels.width.max(pixels.height) > edge {
        return None;
    }
    Some(ColorImage::from_rgba_premultiplied(
        [pixels.width as usize, pixels.height as usize],
        &pixels.premultiplied_rgba,
    ))
}

fn poster(file: File, edge: u32, cancel: &AtomicBool) -> Option<ImageThumbnail> {
    let settings = media_backend::VideoFrame::new(media_backend::VIDEO_FORMATS, edge, edge);
    let source = crate::file_source::FileSource::capture_file(&file).ok()?;
    let output = media_backend::video_frame_request(&settings)
        .ok()?
        .arg_owned_content_file(file)
        .ok()?
        .timeout(Duration::from_secs(4))
        .max_output_bytes(1024 * 1024)
        .run_cancellable(cancel)
        .ok()?;
    let frame = media_backend::decode_video_frame(&output, &settings).ok()??;
    source.check().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(edge);
    limits.max_image_height = Some(edge);
    limits.max_alloc = Some(4 * 1024 * 1024);
    ImageThumbnail::generate_with_limits(frame.png, Some("image/png"), edge, edge, limits)
}

// Obsidian stores paths relative to its vault. Walk up from a held directory,
// stopping at a filesystem boundary. A plain JSON Canvas gets its parent only.
fn resources(path: &Path) -> Option<DocumentResources> {
    let local = kernel_interface::pin_content_directory(path.parent()?).ok()?;
    let device = local.metadata().ok()?.dev();
    let mut dir = local.try_clone().ok()?;
    for _ in 0..8 {
        let here = dir.anchor();
        if here
            .join(".obsidian")
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir())
        {
            return DocumentResources::in_directory(&here).ok();
        }
        let Ok(parent) = kernel_interface::pin_content_directory(&here.join("..")) else {
            break;
        };
        let metadata = parent.metadata().ok()?;
        if metadata.dev() != device || metadata.ino() == dir.metadata().ok()?.ino() {
            break;
        }
        dir = parent;
    }
    DocumentResources::in_directory(&local.anchor()).ok()
}

struct Request {
    name: String,
    kind: Kind,
    index: usize,
}

#[derive(Default)]
pub(super) struct Assets {
    pub(super) textures: HashMap<String, TextureHandle>,
    pub(super) notes: HashMap<String, String>,
    sources: Option<Arc<Sources>>,
    originals: HashMap<String, FileSource>,
    budget: budget::Budget,
    detail: detail::Layer,
    pending: Vec<Request>,
    active: Vec<(Request, Task<Option<Preview>>)>,
    failed: usize,
    total: usize,
}

impl Assets {
    pub(super) fn new(path: &Path, doc: &Document, scope: CompanionScope) -> Self {
        if scope == CompanionScope::SourceOnly {
            return Self::default();
        }
        let mut seen = HashSet::new();
        let mut pending = Vec::new();
        for (index, node) in doc.nodes.iter().enumerate() {
            if let Some(name) = node.body.resource()
                && let Some(kind) = Kind::of(name)
                && seen.insert(name)
            {
                pending.push(Request {
                    name: name.to_owned(),
                    kind,
                    index,
                });
            }
        }
        if pending.is_empty() {
            return Self::default();
        }
        let Some(root) = resources(path) else {
            return Self::default();
        };
        let count = pending
            .iter()
            .filter(|r| r.kind != Kind::Note)
            .count()
            .max(1);
        let budget = budget::Budget::new();
        let sources = Sources {
            root,
            remaining: AtomicU64::new(INPUT_BYTES),
            remaining_notes: AtomicU64::new(NOTE_BYTES),
            edge: budget.capacity.edge(count),
        };
        Self {
            budget,
            sources: Some(Arc::new(sources)),
            total: pending.len(),
            pending,
            ..Self::default()
        }
    }

    pub(super) fn is_pending(&self, name: &str) -> bool {
        self.pending.iter().any(|r| r.name == name)
            || self.active.iter().any(|(r, _)| r.name == name)
    }

    pub(super) fn texture(&self, name: &str) -> Option<&TextureHandle> {
        self.detail
            .textures
            .get(name)
            .map(|item| &item.texture)
            .or_else(|| self.textures.get(name))
    }

    #[cfg(test)]
    pub(super) fn simulate_capacity(&mut self, capacity: Capacity) {
        self.budget = budget::Budget::default();
        self.budget.capacity = capacity;
    }

    #[cfg(test)]
    pub(super) fn upgrades(&self) -> impl ExactSizeIterator<Item = &TextureHandle> {
        self.detail.textures.values().map(|item| &item.texture)
    }

    #[cfg(test)]
    pub(super) fn details_pending(&self) -> bool {
        self.detail.pending()
    }

    pub(super) fn loading(&self) -> bool {
        !self.pending.is_empty() || !self.active.is_empty()
    }

    pub(super) fn status(&self) -> String {
        if self.total == 0 {
            return String::new();
        }
        let mut status = format!(
            " · {}/{} previews",
            self.textures.len() + self.notes.len(),
            self.total
        );
        if self.failed > 0 {
            status.push_str(&format!(" · {} unavailable", self.failed));
        }
        status
    }

    pub(super) fn poll(&mut self, ctx: &egui::Context, scene: &mut paint::Scene) {
        let mut notes_changed = false;
        for i in (0..self.active.len()).rev() {
            let Some(result) = self.active[i].1.poll() else {
                continue;
            };
            let (request, _) = self.active.swap_remove(i);
            match result {
                Ok(Some(Preview::Image(image, source))) => {
                    if let Some(source) = source {
                        self.originals.insert(request.name.clone(), source);
                    }
                    let texture = ctx.load_texture("canvas-image", image, SAMPLER);
                    self.textures.insert(request.name, texture);
                }
                Ok(Some(Preview::Note(text))) => {
                    self.notes.insert(request.name, text);
                    notes_changed = true;
                }
                Err(little_clip_core::jobs::JobError::QueueFull) => self.pending.push(request),
                _ => self.failed += 1,
            }
        }
        if notes_changed {
            scene.preview_notes(self);
        }
    }

    pub(super) fn schedule(
        &mut self,
        ctx: &egui::Context,
        scene: &paint::Scene,
        view: CanvasTransform,
        rect: Rect,
        selected: Option<usize>,
    ) {
        let Some(sources) = &self.sources else { return };
        if self.loading() || !self.originals.is_empty() {
            self.budget.refresh(ctx);
        }
        if !self.loading() {
            self.detail.resize(self.budget.capacity);
            self.detail
                .update(ctx, scene, view, rect, sources, &self.originals);
            return;
        }
        while self.active.len() < self.budget.capacity.in_flight() && !self.pending.is_empty() {
            let next = selected
                .and_then(|i| self.pending.iter().position(|r| r.index == i))
                .or_else(|| {
                    self.pending.iter().position(|r| {
                        let tile = scene.tiles[r.index].rect;
                        Rect::from_min_max(view.point(tile.min), view.point(tile.max))
                            .intersects(rect)
                    })
                })
                .unwrap_or(0);
            let request = self.pending.swap_remove(next);
            let pool = if request.kind == Kind::Video {
                &VIDEOS
            } else {
                &RASTERS
            };
            let source = Arc::clone(sources);
            let name = request.name.clone();
            let kind = request.kind;
            let task = Task::start(pool, Duration::from_secs(30), move |cancel| {
                source.load(&name, kind, cancel)
            });
            self.active.push((request, task));
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }
}
