//! Session-local textures backed by the gallery thumbnail cache. Only this
//! session's tasks can publish to it. Dropping the viewer cancels pending work.
mod budget;
mod detail;
mod folder;
mod motion;
pub(in crate::file_manager) mod playback;
use super::*;
#[cfg(test)]
pub(super) use budget::Capacity;
use clip_studios::text_preview::{MarkdownAssetScope, MarkdownExcerptData, MarkdownExcerptView};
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
    io::Seek,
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
// Keep potentially slow model imports separate from playback and posters.
static DOCUMENTS: LazyLock<BackgroundJobs> = LazyLock::new(|| BackgroundJobs::new(2, IN_FLIGHT));
static VIDEOS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(Pool::External, 1, IN_FLIGHT));

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Image,
    Video,
    Card,
    Metadata,
    Note,
    Folder,
}

impl Kind {
    // Only a file node can name one of these five files. Linked resources
    // inside a model, note or other attachment still use the ordinary rules.
    pub(super) fn attachment(body: &Body) -> Option<(&str, Self)> {
        let name = body.resource()?;
        let path = Path::new(name);
        let kind = match path.file_name()?.to_str()? {
            ".editorconfig" | ".gitignore" | ".gitattributes" | ".zarray" | ".zgroup"
                if matches!(body, Body::File { .. }) && Self::visible(path.parent()?) =>
            {
                Self::Metadata
            }
            _ => Self::of(name)?,
        };
        Some((name, kind))
    }

    fn visible(path: &Path) -> bool {
        path.components().all(|c| match c {
            std::path::Component::CurDir => true,
            std::path::Component::Normal(s) => !s.as_encoded_bytes().starts_with(b"."),
            _ => false,
        })
    }

    pub(super) fn of(name: &str) -> Option<Self> {
        let path = Path::new(name);
        if !Self::visible(path) {
            return None;
        }
        match path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "jpg" | "jpeg" | "insp" | "png" | "apng" | "gif" | "webp" => Some(Self::Image),
            _ if little_clip_core::animation::is_video_path(path) => Some(Self::Video),
            "md" | "markdown" | "mdown" => Some(Self::Note),
            "" if matches!(
                path.file_name()?.to_str()?.to_ascii_lowercase().as_str(),
                "copying" | "license" | "licence"
            ) =>
            {
                Some(Self::Note)
            }
            _ if cards::accepts(path) || path.extension().is_none() => Some(Self::Card),
            _ => Some(Self::Folder),
        }
    }
}

pub(super) struct Markdown(std::cell::RefCell<MarkdownExcerptView>);

impl Markdown {
    fn prepare(
        sources: Arc<Sources>,
        name: &str,
        file: &File,
        text: &str,
        cancel: &AtomicBool,
    ) -> Option<Self> {
        let data = MarkdownExcerptData::prepare(text, 1, cancel).ok()?;
        let source = FileSource::capture_file(file).ok()?;
        let path = source.path().to_owned();
        let dir = path.parent()?.to_owned();
        let note = PathBuf::from(name);
        // Do not grant the Markdown renderer its usual Hugo ancestor search.
        let scope = MarkdownAssetScope::for_source(source)
            .with_authorization(ReadCheck::default(), move |asset| {
                sources.note_image(&note, &dir, asset)
            });
        let view = MarkdownExcerptView::new(data).with_asset_scope(&path, scope);
        Some(Self(std::cell::RefCell::new(view)))
    }
    pub fn show(&self, ui: &mut Ui, palette: &AppPalette, height: f32) {
        let mut view = self.0.borrow_mut();
        view.tick(ui.ctx());
        view.show(ui, height, palette);
    }
}

struct Sources {
    root: Arc<DocumentResources>,
    remaining: AtomicU64,
    remaining_notes: AtomicU64,
    note_images: std::sync::Mutex<HashSet<(PathBuf, PathBuf)>>,
    edge: u32,
}

enum Preview {
    Image(ColorImage, Option<FileSource>),
    Workflow(ColorImage, Arc<clip_file_formats::workflow::Graph>),
    Character(ColorImage, Box<clip_file_formats::character_card::Summary>),
    Note(String, Option<Box<Markdown>>),
    Animated(ColorImage, motion::Animation),
    Card(cards::Card),
}

// Blender takes the saved-picture path first. On focus its full studio
// can also keep that picture if the isolated copy has no importable mesh.
pub(super) fn spatial_asset(path: &Path, file: &File) -> bool {
    use little_clip_core::model3d;
    (model3d::is_spatial(path)
        && !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("blend")))
        || model3d::colmap_input(path, file)
}

// Both board tiles and focused models resolve meshes relative to the robot,
// never the process working directory. The board also charges its byte budget.
pub(super) fn spatial_model(
    path: &Path,
    file: &mut File,
    preview: bool,
    cancel: &AtomicBool,
    mut open: impl FnMut(&str) -> Option<File>,
) -> Result<little_clip_core::model3d::Model3d, String> {
    little_clip_core::model3d::Model3d::load_spatial_input(
        path,
        file,
        preview,
        cancel,
        |relative| {
            let name = path.parent()?.join(relative);
            let name = name.to_str()?;
            Kind::of(name)?;
            open(name)
        },
    )
}

impl Sources {
    fn note_image(&self, note: &Path, dir: &Path, asset: &Path) -> Result<ReadCheck, String> {
        let tail = asset.strip_prefix(dir).map_err(|e| e.to_string())?;
        let reference = note.parent().ok_or("Missing note folder")?.join(tail);
        let name = reference.to_str().ok_or("Invalid image path")?;
        if Kind::of(name).is_none() || !little_clip_core::item::is_image_path(asset) {
            return Err("Unsupported note image".into());
        }
        let file = self.root.open_reference(name).map_err(|e| e.to_string())?;
        let held = FileSource::capture_file(&file)?;
        if held.path() != asset || held.observed_size() > 16 * 1024 * 1024 {
            return Err("Note image unavailable".into());
        }
        // Each excerpt has its own 1280px texture cache. Limit the board
        // total, without charging again when a cached image is revalidated.
        let key = (note.to_owned(), reference);
        let mut images = self
            .note_images
            .lock()
            .map_err(|_| "Image cache unavailable")?;
        if images.len() >= 12 && !images.contains(&key) {
            return Err("Canvas note image budget exhausted".into());
        }
        images.insert(key);
        Ok(ReadCheck::new(move |_| held.check()))
    }

    fn admit(&self, name: &str, kind: Kind) -> Option<File> {
        let file = match kind {
            Kind::Folder => return None,
            Kind::Metadata => self.root.open_reference_no_links(name),
            _ => self.root.open_reference(name),
        }
        .ok()?;
        let size = file.metadata().ok()?.len();
        // A movie poster is sampled through a size- and time-limited child,
        // without buffering the source. Charge a bounded probe per movie.
        let size = match kind {
            Kind::Video => size.min(8 * 1024 * 1024),
            // A compressed or tiny document can still retain sizeable geometry
            // or syntax runs. Bound their total count independently of input size.
            // These inventories use bounded random-access readers on the held
            // file. A volume or dataset may be much larger than its preview.
            Kind::Card
                if matches!(
                    little_clip_core::file_format::lowercase_extension(Path::new(name)).as_deref(),
                    Some(
                        "iso"
                            | "squashfs"
                            | "sqfs"
                            | "vpk"
                            | "hdf"
                            | "h5"
                            | "hdf5"
                            | "nc"
                            | "nc4"
                            | "lbrn"
                            | "lbrn2"
                            | "nii"
                            | "nrrd"
                            | "mcap"
                            | "bag"
                            | "npy"
                            | "npz"
                            | "mat"
                            | "zarr"
                            | "grib"
                            | "grb"
                            | "grib2"
                            | "grb2"
                    )
                ) =>
            {
                size.clamp(512 * 1024, 32 << 20)
            }
            Kind::Card
                if little_clip_core::model3d::is_survey(Path::new(name))
                    || little_clip_core::file_format::inspection_extension(Path::new(name))
                        .as_deref()
                        == Some("nii.gz") =>
            {
                size.clamp(512 * 1024, 32 << 20)
            }
            Kind::Card | Kind::Folder => size.max(512 * 1024),
            Kind::Note | Kind::Metadata => size.max(4096),
            Kind::Image => size,
        };
        let (budget, limit) = match kind {
            Kind::Note => (&self.remaining_notes, 64 * 1024),
            Kind::Metadata => (&self.remaining_notes, 256 * 1024),
            Kind::Card | Kind::Folder => (&self.remaining, 256 * 1024 * 1024),
            Kind::Image | Kind::Video => (&self.remaining, 64 * 1024 * 1024),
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

    fn load(self: &Arc<Self>, name: &str, kind: Kind, cancel: &AtomicBool) -> Option<Preview> {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let file = match self.admit(name, kind) {
            Some(file) => file,
            None if kind == Kind::Metadata => return None,
            None => return self.folder(name, cancel),
        };
        // Transport streams and TypeScript share .ts. Probe the held input,
        // never the path supplied by the canvas.
        let kind = if kind == Kind::Video
            && little_clip_core::text_format::typescript_suffix(Path::new(name))
        {
            let mut head = [0; little_clip_core::text_format::TYPESCRIPT_PROBE_BYTES];
            let n = file.read_at(&mut head, 0).ok()?;
            if little_clip_core::text_format::typescript_bytes(&head[..n]) {
                Kind::Card
            } else {
                kind
            }
        } else {
            kind
        };
        match kind {
            Kind::Folder => None,
            Kind::Card => self.card(file, name, cancel),
            Kind::Metadata => cards::metadata(file, name, self.edge, cancel).map(Preview::Card),
            Kind::Note => self.note(&file, name, cancel),
            Kind::Video => {
                let pixels = poster(file, self.edge.min(384), cancel)?;
                Some(Preview::Image(color_image(pixels, self.edge)?, None))
            }
            Kind::Image => self.image(file, cancel),
        }
    }

    fn scene_tile(&self, mut file: File, path: &Path, cancel: &AtomicBool) -> Option<Preview> {
        let image = if !little_clip_core::model3d::materials::is_material_file(path) {
            let model = spatial_model(path, &mut file, true, cancel, |name| {
                self.admit(name, Kind::Card)
            })
            .ok()?;
            crate::file_manager::scene_strip::spatial_thumbnail(model, self.edge, cancel).ok()?
        } else {
            cards::specimens(&mut file, path, self.edge, cancel, |name| {
                Kind::of(name)?;
                self.admit(name, Kind::Image)
            })?
        };
        Some(Preview::Image(image, None))
    }

    fn card(&self, mut file: File, name: &str, cancel: &AtomicBool) -> Option<Preview> {
        let path = Path::new(name);
        if spatial_asset(path, &file)
            || little_clip_core::model3d::materials::is_material_file(path)
        {
            return self.scene_tile(file, path, cancel);
        }
        if little_clip_core::file_format::Format::for_path(Path::new(name))
            == Some(little_clip_core::file_format::Format::Geography)
        {
            let doc = little_clip_core::geography::Document::from_map_source(
                Path::new(name),
                &mut file,
                cancel,
                |relative| self.admit(relative.to_str()?, Kind::Card),
            )
            .ok()?;
            let (_, preview) = clip_studios::geography::Preview::from_document(doc);
            return Some(Preview::Card(cards::Card::Map(Box::new(preview))));
        }
        // Only the matching SigMF pair may share a private working directory.
        // Both members must independently pass the board's path and byte limits.
        let companion = if little_clip_core::engineering::iq::is_sigmf_path(path) {
            let meta = path.extension()?.eq_ignore_ascii_case("sigmf-meta");
            let other = path.with_extension(if meta { "sigmf-data" } else { "sigmf-meta" });
            let file = self.admit(other.to_str()?, Kind::Card)?;
            Some((other, file))
        } else {
            None
        };
        match cards::load_scoped(
            &mut file,
            name,
            self.edge,
            cancel,
            companion,
            Some(&self.root),
        )? {
            cards::Output::Card(card) => Some(Preview::Card(card)),
            cards::Output::Pixels(pixels) => Some(Preview::Image(pixels, None)),
        }
    }

    fn note(self: &Arc<Self>, file: &File, name: &str, cancel: &AtomicBool) -> Option<Preview> {
        let held = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
        let data = crate::file_source::read_file_snapshot(&held, 64 * 1024).ok()?;
        let text = String::from_utf8(data).ok()?;
        if let Some(matched) = clip_file_formats::license::recognize(Path::new(name), &text) {
            return Some(Preview::Card(cards::Card::License(matched)));
        }
        let markdown = Markdown::prepare(self.clone(), name, file, &text, cancel).map(Box::new);
        Some(Preview::Note(text, markdown))
    }

    fn image(&self, mut file: File, cancel: &AtomicBool) -> Option<Preview> {
        let source = FileSource::capture_file(&file).ok()?;
        let mut head = [0; 32];
        let n = file.read_at(&mut head, 0).ok()?;
        use image::ImageFormat::{Gif, Jpeg, Png, WebP};
        let format = image::guess_format(&head[..n]).ok()?;
        if !matches!(format, Png | Jpeg | Gif | WebP) {
            return None;
        }
        let pixels = raster(&file, &source, self.edge, cancel)?;
        // The gallery never upscales. An undersized result already
        // contains all available pixels.
        let can_refine = pixels.width.max(pixels.height) == self.edge;
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let pixels = color_image(pixels, self.edge)?;
        if matches!(format, Png | WebP) {
            let embedded = clip_file_formats::character_card::ImageMetadata::read(
                &mut std::io::BufReader::new(&file),
                cancel,
            );
            source.check_file(&file).ok()?;
            if let Some(card) = embedded.card {
                return Some(Preview::Character(pixels, Box::new(card)));
            }
            if let Some(graph) = embedded.workflow {
                return Some(Preview::Workflow(pixels, graph));
            }
        }
        file.rewind().ok()?;
        if motion::animated(&file, format) {
            return Some(Preview::Animated(
                pixels,
                motion::Animation { source, format },
            ));
        }
        Some(Preview::Image(pixels, can_refine.then_some(source)))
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

pub(super) fn color_image(pixels: ImageThumbnail, edge: u32) -> Option<ColorImage> {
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
    let output =
        media_backend::preview_frame(file, &settings, Duration::from_secs(4), 1024 * 1024, cancel)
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
    pub(super) cards: HashMap<String, cards::Card>,
    pub(super) notes: HashMap<String, String>,
    pub(super) markdown: HashMap<String, Box<Markdown>>,
    sources: Option<Arc<Sources>>,
    player: Option<playback::Playback>,
    motion: motion::Motion,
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
        let Some(root) = resources(path) else {
            return Self::default();
        };
        Self::confined(Arc::new(root), doc)
    }
    pub(super) fn confined(root: Arc<DocumentResources>, doc: &Document) -> Self {
        let mut seen = HashSet::new();
        let mut pending = Vec::new();
        for (index, node) in doc.nodes.iter().enumerate() {
            if let Some((name, kind)) = Kind::attachment(&node.body)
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
            note_images: Default::default(),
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

    pub(super) fn animation_controls(&mut self, ui: &mut Ui, name: &str) {
        if self.motion.animations.contains_key(name) {
            let paused = self.motion.paused.contains(name);
            if ui
                .button(if paused {
                    "Play animation"
                } else {
                    "Show still"
                })
                .clicked()
            {
                if paused {
                    self.motion.paused.remove(name);
                } else {
                    self.motion.paused.insert(name.to_owned());
                }
            }
        }
    }

    pub(super) fn is_pending(&self, name: &str) -> bool {
        self.pending.iter().any(|r| r.name == name)
            || self.active.iter().any(|(r, _)| r.name == name)
    }

    pub(super) fn texture(&self, name: &str) -> Option<&TextureHandle> {
        if let Some(texture) = self
            .player
            .as_ref()
            .filter(|p| p.name == name)
            .and_then(|p| p.texture())
        {
            return Some(texture);
        }
        self.motion
            .texture(name)
            .or_else(|| self.detail.textures.get(name).map(|item| &item.texture))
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

    pub(super) fn allowed<'a>(&self, body: &'a Body) -> Option<&'a str> {
        self.sources.as_ref()?;
        Kind::attachment(body).map(|(name, _)| name)
    }
    pub(super) fn player(&mut self) -> Option<&mut playback::Playback> {
        self.player.as_mut()
    }
    pub(super) fn resources(&self) -> Option<Arc<DocumentResources>> {
        Some(self.sources.as_ref()?.root.clone())
    }
    pub(super) fn status(&self) -> String {
        if self.total == 0 {
            return String::new();
        }
        let mut status = format!(
            " · {}/{} previews",
            self.textures.len() + self.notes.len() + self.cards.len(),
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
                Ok(Some(Preview::Workflow(image, graph))) => {
                    let texture = ctx.load_texture("workflow", image, SAMPLER);
                    self.cards
                        .insert(request.name, cards::Card::Workflow(graph, Some(texture)));
                }
                Ok(Some(Preview::Character(image, card))) => {
                    let texture = ctx.load_texture("canvas-character", image, SAMPLER);
                    self.cards
                        .insert(request.name, cards::Card::Character(card, texture));
                }
                Ok(Some(Preview::Animated(image, animation))) => {
                    self.motion
                        .animations
                        .insert(request.name.clone(), animation);
                    self.textures.insert(
                        request.name,
                        ctx.load_texture("canvas-poster", image, SAMPLER),
                    );
                }
                Ok(Some(Preview::Card(mut card))) => {
                    if let cards::Card::Record(record) = &mut card {
                        record.upload(ctx);
                    }
                    self.cards.insert(request.name, card);
                }
                Ok(Some(Preview::Note(text, markdown))) => {
                    if let Some(markdown) = markdown {
                        self.markdown.insert(request.name.clone(), markdown);
                    }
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
        if self.loading() || !self.originals.is_empty() || !self.motion.animations.is_empty() {
            self.budget.refresh(ctx);
        }
        if self.budget.capacity == budget::Capacity::Pressured && selected.is_none() {
            self.motion.suspend();
        } else {
            self.motion
                .update(ctx, sources, scene, view, rect, selected);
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
            let pool = match request.kind {
                Kind::Card | Kind::Metadata | Kind::Folder => &DOCUMENTS,
                Kind::Video => &VIDEOS,
                _ => &RASTERS,
            };
            let source = Arc::clone(sources);
            let name = request.name.clone();
            let kind = request.kind;
            let task = Task::start(pool, Duration::from_secs(30), move |cancel| {
                source.load(&name, kind, cancel)
            })
            .with_response_deadline(Duration::from_secs(60));
            self.active.push((request, task));
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

#[cfg(test)]
#[test]
fn pinned_model_tiles_resolve_meshes_relative_to_the_robot() {
    let folder = tempfile::tempdir().unwrap();
    let sub = folder.path().join("parts");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(sub.join("arm.urdf"),br#"<robot><link name="arm"><visual><geometry><mesh filename="part.ply"/></geometry></visual></link></robot>"#).unwrap();
    std::fs::write(
        sub.join("part.ply"),
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../little-clip-core/tests/fixtures/models/face.ply"
        )),
    )
    .unwrap();
    let sources = example_sources(folder.path());
    let Some(Preview::Image(tile, _)) =
        sources.load("parts/arm.urdf", Kind::Card, &AtomicBool::new(false))
    else {
        panic!("Missing robot tile")
    };
    let pixels = tile.pixels();
    // The origin alone paints a two-pixel square. A held mesh adds edges.
    assert!(pixels.iter().filter(|c| **c != pixels[0]).count() > 20);
}

#[cfg(test)]
fn example_sources(dir: &Path) -> Arc<Sources> {
    Arc::new(Sources {
        root: Arc::new(DocumentResources::in_directory(dir).unwrap()),
        remaining: AtomicU64::new(INPUT_BYTES),
        remaining_notes: AtomicU64::new(NOTE_BYTES),
        note_images: Default::default(),
        edge: 120,
    })
}

#[cfg(test)]
#[test]
fn blender_tiles_keep_the_saved_picture_without_an_importable_mesh() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("saved.BLEND");
    // A 64-bit little-endian TEST block with a 2×1 picture, no scene data.
    let mut bytes = b"BLENDER-v300TEST".to_vec();
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&[0; 16]);
    bytes.extend_from_slice(&[2, 0, 0, 0, 1, 0, 0, 0, 255, 0, 0, 255, 0, 0, 255, 255]);
    std::fs::write(&file, bytes).unwrap();
    let tile = example_sources(dir.path()).load(
        "saved.BLEND",
        Kind::of("saved.BLEND").unwrap(),
        &false.into(),
    );
    let Some(Preview::Image(image, _)) = tile else {
        panic!("Missing Blender picture")
    };
    assert_eq!(image.resolution(), [2, 1]);
    assert_eq!(image.pixels(), &[egui::Color32::RED, egui::Color32::BLUE]);
}

#[cfg(test)]
#[test]
#[ignore = "requires BLEND_TEST_FILE with importable meshes and no saved preview, Assimp and bubblewrap"]
fn blender_mesh_can_supply_the_missing_cover_in_files_and_canvas() {
    let project = PathBuf::from(std::env::var_os("BLEND_TEST_FILE").unwrap());
    let name = project.file_name().unwrap().to_str().unwrap();
    let token = AtomicBool::new(false);
    assert!(little_clip_core::blend_image::thumbnail(&project, &token).is_err());
    let strip = crate::file_manager::blend_preview::load(&project, &token);
    assert!(strip.image.is_some(), "{}", strip.detail);
    let tile = example_sources(project.parent().unwrap()).load(name, Kind::Card, &token);
    let Some(Preview::Image(image, _)) = tile else {
        panic!("Missing mesh tile")
    };
    assert!(image.pixels().iter().any(|p| *p != image.pixels()[0]));
}

#[cfg(test)]
#[test]
fn colmap_reconstruction_shares_guarded_companions_in_files_and_canvas() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../little-clip-core/tests/fixtures/models")
        .canonicalize()
        .unwrap();
    let sources = example_sources(&folder);
    let token = AtomicBool::new(false);
    let dir =
        crate::file_manager::filesystem::read_directory(&folder.join("colmap"), &token).unwrap();
    for entry in &dir.entries {
        assert!(entry.is_scene());
        let frame = crate::file_manager::scene_strip::test_first_frame(entry).unwrap();
        assert!(frame.pixels().any(|p| p != frame.get_pixel(0, 0)));
        let name = format!("colmap/{}", entry.name);
        let Some(Preview::Image(tile, _)) = sources.load(&name, Kind::Card, &token) else {
            panic!("{name}")
        };
        assert!(tile.pixels().iter().any(|p| *p != tile.pixels()[0]));
    }
}

#[cfg(test)]
#[test]
fn materials_load_only_the_companion_inside_their_own_folder() {
    use clip_file_formats::{inspection::Visual, reference::Content};
    let folder = tempfile::tempdir().unwrap();
    let sub = folder.path().join("materials");
    std::fs::create_dir(&sub).unwrap();
    let texture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../clip-file-formats/tests/fixtures/harbor.vtf");
    std::fs::copy(&texture, sub.join("local.vtf")).unwrap();
    std::fs::copy(texture, folder.path().join("outside.vtf")).unwrap();
    let sources = example_sources(folder.path());
    for (name, permitted) in [("local", true), ("../outside", false)] {
        std::fs::write(
            sub.join("paint.vmt"),
            format!(r#"LightmappedGeneric {{ "$basetexture" "{name}" }}"#),
        )
        .unwrap();
        let Some(Preview::Card(cards::Card::Record(card))) =
            sources.load("materials/paint.vmt", Kind::Card, &AtomicBool::new(false))
        else {
            panic!("Missing material")
        };
        let Some(Content::Inspection(report)) = card.reference() else {
            panic!()
        };
        assert_eq!(matches!(report.visual, Visual::Asset(_)), permitted);
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires bubblewrap and Zarr"]
fn zarr_directory_strip_and_canvas_resolve_the_same_marker_and_chunk() {
    use clip_file_formats::{inspection::Visual, reference::Content};
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("dataset.zarr");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join(".zarray"),r#"{"zarr_format":2,"filters":null,"compressor":null,"order":"C","dtype":"|u1","shape":[2,2],"chunks":[2,2],"fill_value":0}"#).unwrap();
    std::fs::write(folder.join("0.0"), [4, 3, 2, 1]).unwrap();
    let token = AtomicBool::new(false);
    let strip = crate::file_manager::reference::load(&folder, &token);
    let sources = example_sources(tmp.path());
    let Some(Preview::Card(cards::Card::Record(card))) =
        sources.load("dataset.zarr", Kind::Card, &token)
    else {
        panic!("Missing Zarr card")
    };
    for data in [strip.reference().map(AsRef::as_ref), card.reference()] {
        let Some(Content::Inspection(report)) = data else {
            panic!("Missing Zarr data")
        };
        let Visual::Arrays(arrays) = &report.visual else {
            panic!()
        };
        assert_eq!(
            arrays.first.as_ref().unwrap().values,
            [Some(4.), Some(3.), Some(2.), Some(1.)]
        );
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires bubblewrap and Python with Pillow"]
fn pixelmator_packages_share_the_preview_across_files_and_canvas() {
    use crate::file_manager::reference;
    use clip_file_formats::{inspection::Visual, reference::Content};
    use little_clip_core::eda::CompanionScope;
    let tmp = tempfile::tempdir().unwrap();
    let token = AtomicBool::new(false);
    let sources = example_sources(tmp.path());
    for ext in ["pxm", "pxd"] {
        let name = format!("harbor.{ext}");
        let folder = tmp.path().join(&name);
        let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../clip-file-formats/tests/fixtures")
            .join(&name);
        zip::ZipArchive::new(File::open(sample).unwrap())
            .unwrap()
            .extract(&folder)
            .unwrap();
        let strip = reference::load(&folder, &token);
        let marker = reference::package_metadata(&folder).unwrap();
        reference::Viewer::load(&marker, &token, CompanionScope::Local).unwrap();
        let Some(Preview::Card(cards::Card::Record(card))) =
            sources.load(&name, Kind::Card, &token)
        else {
            panic!("Missing package on Canvas: {name}");
        };
        for data in [strip.reference().map(AsRef::as_ref), card.reference()] {
            let Some(Content::Inspection(report)) = data else {
                panic!("Missing artwork in {name}")
            };
            let Visual::Artwork(art) = &report.visual else {
                panic!("Missing artwork for {name}")
            };
            assert!(!art.previews.is_empty());
            assert_eq!(report.summary, "520 × 320 px · 4 layers");
        }
    }
}

#[cfg(test)]
#[test]
fn ros2_recording_folders_need_a_manifest_and_canvas_budget() {
    use clip_file_formats::{inspection::Visual, reference::Content};
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("mission");
    std::fs::create_dir(&folder).unwrap();
    let sources = example_sources(tmp.path());
    let marker = folder.join("metadata.yaml");
    let token = &false.into();
    std::fs::write(&marker, "name: ordinary folder\n").unwrap();
    let entry = || {
        little_clip_core::file_inventory::read_entry(
            std::fs::read_dir(tmp.path())
                .unwrap()
                .next()
                .unwrap()
                .unwrap(),
            true,
        )
    };
    assert!(!entry().is_document_package());
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../clip-file-formats/tests/fixtures/rover.mcap"),
        folder.join("data.mcap"),
    )
    .unwrap();
    std::fs::write(&marker,"rosbag2_bagfile_information:\n  storage_identifier: mcap\n  relative_file_paths: [data.mcap]\n").unwrap();
    assert!(entry().is_document_package());
    let Some(Preview::Card(cards::Card::Record(card))) =
        sources.load("mission", Kind::Folder, token)
    else {
        panic!("Missing recording card")
    };
    let strip = crate::file_manager::reference::load(&folder, token);
    for data in [strip.reference().map(AsRef::as_ref), card.reference()] {
        let Some(Content::Inspection(report)) = data else {
            panic!()
        };
        assert!(matches!(report.visual, Visual::Recording(_)));
    }
    sources.remaining.store(0, Ordering::Relaxed);
    assert!(matches!(
        sources.load("mission", Kind::Folder, token),
        Some(Preview::Card(cards::Card::Label(_)))
    ));
}
