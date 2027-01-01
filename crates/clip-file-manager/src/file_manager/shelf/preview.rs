//! Small, bounded previews for visible Shelf cards; file reads stay on workers.

mod priority;
use super::super::content::Payload;
use super::super::display_path;
use super::super::image_strip::CameraDetails;
use super::super::text_strip;
use crate::icons::Icon;
use little_clip_core::eda::CompanionScope;
use little_clip_core::ipc::{IpcRequest, IpcResponse};
use little_clip_core::jobs::JobReceiver;
use little_clip_core::{
    BackgroundJobs, ClipItem, ClipPayload, ImageThumbnail, JobError, JobTicket, SlotId,
};
use priority::NextPass;
pub(in crate::file_manager) use priority::{FrameQueue, StripCells};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

#[derive(Clone)]
pub(in crate::file_manager) enum Source {
    ArchiveMember(super::super::container_preview::archive::Request),
    Checked {
        source: Box<Source>,
        path: PathBuf,
        context: super::super::search::PreviewContext,
    },
    Payload(Payload),
    Slot(SlotId, uuid::Uuid),
    Gallery {
        path: PathBuf,
        revision: u64,
        edge: u32,
        orientation: Option<u8>,
        animate: bool,
    },
    StudioPhoto {
        path: PathBuf,
        snapshot: Option<crate::image_preview::DisplayImageSnapshotRequest>,
    },
    Photo {
        path: PathBuf,
        revision: u64,
    },
    Music(PathBuf, bool),
    Waveform(PathBuf),
    Dadaspec {
        path: PathBuf,
        width: u32,
    },
    Text(PathBuf),
    Markdown {
        source: crate::file_source::FileSource,
        line: usize,
    },
    System(PathBuf),
    Binary(PathBuf),
    Font(PathBuf),
    Notebook(PathBuf),
    Book(PathBuf),
    Calendar(PathBuf),
    Reference(PathBuf),
    Canvas(PathBuf),
    Base(PathBuf),
    Cartridge(PathBuf),
    Database(PathBuf),
    Spreadsheet(PathBuf, u64),
    Geography(PathBuf),
    Minecraft(PathBuf, u64),
    Toolpath(PathBuf),
    Engineering(super::super::document_format::Format, PathBuf),
    Embroidery(PathBuf),
    Eda(PathBuf, u64),
    SpiceArtwork {
        path: PathBuf,
        revision: u64,
        document: Arc<little_clip_core::eda::spice::SpiceNetlistDocument>,
    },
    SpiceWaveform(PathBuf),
    VcvPatch(PathBuf),
    VcvRaster(super::super::vcv_strip::RasterRequest),
    Multisample(PathBuf),
    Mail(PathBuf),
    Subtitle(PathBuf),
    FontRaster {
        document: Arc<super::super::font_strip::Document>,
        width: u32,
        height: u32,
        color: [u8; 3],
    },
    BinaryRaster {
        document: Arc<super::super::binary_strip::Document>,
        width: u32,
        height: u32,
    },
    Midi(PathBuf),
    Blend(PathBuf),
    Brush {
        path: PathBuf,
        revision: u64,
    },
    BrushStroke(super::super::brush_strip::StrokeRequest),
    Material(super::super::material_strip::Request),
    MidiRaster {
        document: Arc<super::super::midi_strip::Document>,
        width: u32,
        height: u32,
        colors: Vec<[u8; 3]>,
    },
    Handwritten(PathBuf),
    OfficeSummary(PathBuf, u64),
    PdfPage {
        path: PathBuf,
        page: usize,
        edge: u32,
    },
    TextRaster {
        document: Arc<super::super::text_strip::Document>,
        width: u32,
        height: u32,
        colors: [[u8; 3]; 9],
    },
}

pub(in crate::file_manager) fn load_engineering(
    format: super::super::document_format::Format,
    path: &Path,
    cancel: &AtomicBool,
) -> Data {
    use super::super::document_format::Format;
    type Loader = fn(&Path, &AtomicBool) -> Data;
    let load: Loader = match format {
        Format::AnalysisSession => super::super::signal_view::session::preview,
        Format::Oscilloscope | Format::PowerRecording => super::super::scope_view::strip::load,
        Format::Touchstone => super::super::touchstone_view::strip::load,
        Format::LogicCapture => super::super::logic_view::strip::load,
        Format::PacketCapture => super::super::packets_view::strip::load,
        Format::CanCapture => super::super::can_view::strip::load,
        Format::PulseSignals => super::super::pulse_view::strip::load,
        Format::TagCapture | Format::OneWire => super::super::tags_view::strip::load,
        Format::Flowgraph => super::super::flowgraph_view::strip::load,
        Format::IqCapture => super::super::iq_view::strip::load,
        Format::RadioProgramming => super::super::radio_view::strip::load,
        _ => {
            return Data::new(
                super::super::display_path(path),
                "File".to_owned(),
                crate::icons::Icon::Text,
            );
        }
    };
    load(path, cancel)
}

// One visible burst can keep the four decoder threads busy between UI frames.
// This bounds in-flight results, not worker concurrency. Offscreen jobs still retire.
const VISIBLE_BURST: usize = 10;
pub(in crate::file_manager) const PREVIEW_WORKERS: usize = 4;

impl Source {
    fn raw_photo(&self) -> bool {
        matches!(self,Self::Photo {path,..} if little_clip_core::raw_image::is_raw_image_path(path))
    }

    fn is_gallery(&self) -> bool {
        match self {
            Self::Checked { source, .. } => source.is_gallery(),
            Self::Gallery { .. } => true,
            _ => false,
        }
    }

    pub fn checked(self, path: &Path, context: &super::super::search::PreviewContext) -> Self {
        if context.active() {
            Self::Checked {
                source: Box::new(self),
                path: path.into(),
                context: context.clone(),
            }
        } else {
            self
        }
    }
    pub fn for_document(
        format: super::super::document_format::Format,
        path: PathBuf,
        revision: u64,
    ) -> Source {
        use super::super::document_format::Format;
        match format {
            Format::Font => Source::Font(path),
            Format::Notebook => Source::Notebook(path),
            Format::Book => Source::Book(path),
            Format::Mail => Source::Mail(path),
            Format::Calendar => Source::Calendar(path),
            Format::Reference => Source::Reference(path),
            Format::JsonCanvas => Source::Canvas(path),
            Format::ObsidianBase => Source::Base(path),
            Format::Cartridge => Source::Cartridge(path),
            Format::Database => Source::Database(path),
            Format::Spreadsheet => Source::Spreadsheet(path, revision),
            Format::Geography => Source::Geography(path),
            Format::Toolpath => Source::Toolpath(path),
            Format::Embroidery => Source::Embroidery(path),
            Format::VcvPatch => Source::VcvPatch(path),
            Format::Multisample => Source::Multisample(path),
            Format::Subtitle => Source::Subtitle(path),
            Format::Eda => Source::Eda(path, revision),
            format => Source::Engineering(format, path),
        }
    }
    fn execution(&self) -> (&'static BackgroundJobs, usize, u64) {
        match self {
            Self::Checked { source, .. } if source.raw_photo() => {
                (priority::sensor(), VISIBLE_BURST, 30)
            }
            Self::Checked { source, .. } => source.execution(),
            Self::ArchiveMember(_) => (&super::super::container_preview::archive::JOBS, 2, 10),
            Self::Minecraft(..) => (&super::super::minecraft::PREVIEW_JOBS, 2, 30),
            Self::System(_) => (super::super::system::jobs(), 2, 3),
            Self::Music(..) | Self::Waveform(_) | Self::Dadaspec { .. } => {
                (music_preview_jobs(), music_preview_workers(), 30)
            }
            Self::VcvPatch(_) | Self::VcvRaster(_) => {
                (&super::super::vcv_strip::PREVIEW_JOBS, 2, 20)
            }
            Self::SpiceArtwork { document, .. } => {
                use super::super::eda::{LARGE_SPICE_JOBS, SPICE_LAYOUT_SECONDS};
                if document.expensive_schematic(document.initial_schematic_scope()) {
                    (&LARGE_SPICE_JOBS, 1, SPICE_LAYOUT_SECONDS)
                } else {
                    (text_preview_jobs(), 4, SPICE_LAYOUT_SECONDS)
                }
            }
            Self::Payload(Payload::Files { paths, .. }) if matches!(paths.as_slice(), [path] if little_clip_core::pdf::is_pdf_path(path)) => {
                (text_preview_jobs(), VISIBLE_BURST, 15)
            }
            Self::Payload(Payload::Files { paths, .. }) if matches!(paths.as_slice(), [path] if little_clip_core::is_video_path(path)) =>
            {
                // The small poster shares the timeline's probe. Keep visible
                // rows moving even when all full timeline workers are busy.
                (gallery_preview_jobs(), VISIBLE_BURST, 15)
            }
            Self::Payload(Payload::Files { paths, .. }) if matches!(paths.as_slice(), [path] if little_clip_core::document::is_office_document(path)) =>
            {
                // Keep isolated converters off both the summary and global pools.
                static DOCUMENTS: std::sync::LazyLock<BackgroundJobs> =
                    std::sync::LazyLock::new(|| BackgroundJobs::new(2, 2));
                (&DOCUMENTS, 4, 30)
            }
            Self::Gallery { .. }
            | Self::Handwritten(_)
            | Self::PdfPage { .. }
            | Self::StudioPhoto { .. }
            | Self::Blend(_)
            | Self::Brush { .. }
            | Self::BrushStroke(_) => (gallery_preview_jobs(), 4, 15),
            Self::Photo { .. } => (gallery_preview_jobs(), VISIBLE_BURST, 15),
            Self::Text(_)
            | Self::OfficeSummary(..)
            | Self::Markdown { .. }
            | Self::Font(_)
            | Self::Subtitle(_)
            | Self::Notebook(_)
            | Self::Book(_)
            | Self::Calendar(_)
            | Self::Reference(_)
            | Self::Canvas(_)
            | Self::Base(_)
            | Self::Cartridge(_)
            | Self::Spreadsheet(..)
            | Self::Database(_)
            | Self::Geography(_)
            | Self::Toolpath(_)
            | Self::Engineering(..)
            | Self::Embroidery(_)
            | Self::Eda(..)
            | Self::SpiceWaveform(..)
            | Self::Multisample(_)
            | Self::Mail(_)
            | Self::FontRaster { .. }
            | Self::Binary(_)
            | Self::BinaryRaster { .. }
            | Self::TextRaster { .. }
            | Self::Midi(_)
            | Self::MidiRaster { .. }
            | Self::Material(_) => (text_preview_jobs(), VISIBLE_BURST, 30),
            _ => (BackgroundJobs::global(), 1, 15),
        }
    }

    fn response_timeout(&self, execution_seconds: u64) -> Option<Duration> {
        match self {
            Self::System(_) => Some(super::super::system::RESPONSE_DEADLINE),
            Self::SpiceArtwork { .. } => Some(Duration::from_secs(execution_seconds)),
            Self::Checked { source, .. } if !matches!(source.as_ref(), Self::System(_)) => {
                source.response_timeout(execution_seconds)
            }
            _ => None,
        }
    }

    fn load(self, token: &AtomicBool) -> Data {
        if let Self::Reference(path) = &self
            && let Some(data) = super::super::reference::cached_strip(path, token)
        {
            return data;
        }
        let mut data = self.load_scoped(CompanionScope::Local, token);
        // Shelf and list rows draw just the primary image. Full viewers and
        // Canvas load their own reports and keep the per-sheet artwork.
        super::super::reference::discard_sheet_images(&mut data);
        data
    }

    pub(in crate::file_manager) fn load_scoped(
        self,
        scope: CompanionScope,
        token: &AtomicBool,
    ) -> Data {
        match self {
            Self::Checked {
                source,
                path,
                context,
            } => context
                .read(&path, token, || {
                    Ok(source.load_scoped(CompanionScope::SourceOnly, token))
                })
                .unwrap_or_else(|error| {
                    Data::new("Preview unavailable".into(), error, Icon::Alert)
                }),
            Source::StudioPhoto { path, snapshot } => {
                let mut data = Data::new(display_path(&path), "Photo".into(), Icon::Image);
                data.image = if let Some(snapshot) = snapshot {
                    let image = image::DynamicImage::ImageRgba8(snapshot.compose())
                        .thumbnail(160, 100)
                        .to_rgba8();
                    Some(ImageThumbnail::from_rgba(image))
                } else {
                    let source = crate::file_source::FileSource::capture(&path).ok();
                    source.and_then(|source| {
                        let orientation = super::super::gallery::metadata::probe_current(&path)
                            .map_or(1, |metadata| metadata.orientation);
                        let thumbnail =
                            super::super::gallery::thumbnail::load(&path, 160, orientation, token)?;
                        (crate::file_source::FileSource::capture(&path).ok()? == source)
                            .then_some(thumbnail)
                    })
                };
                data
            }
            Source::Payload(payload) => payload_preview(&payload, scope, token),
            Source::ArchiveMember(request) => {
                super::super::container_preview::archive::preview(&request, token)
            }
            Source::Slot(slot, expected) => slot_preview(slot, expected),
            Source::Gallery {
                path,
                revision,
                edge,
                orientation,
                animate,
            } => gallery_preview(&path, revision, edge, orientation, animate, token),
            Source::Photo { path, revision } => {
                super::super::image_strip::load(&path, revision, token)
            }
            Source::Dadaspec { path, width } => {
                super::super::music::preview::load_dadaspec(&path, width, token)
            }
            Source::Music(path, spectrum) => {
                super::super::music::preview::load(&path, spectrum, token)
            }
            Source::Waveform(path) => super::super::music::preview::load_peaks(&path, token),
            Source::Blend(path) => super::super::blend_preview::load(&path, token),
            Source::Brush { path, revision } => {
                super::super::brush_strip::load_listing(&path, revision, token)
            }
            Source::BrushStroke(request) => request.render(),
            Source::Material(request) => request.load(token),
            Source::Handwritten(path) => {
                let mut data = Data::new(display_path(&path), "Notebook".into(), Icon::Pdf);
                match little_clip_core::notebook::inspect_candidate(&path, token) {
                    Ok(Some(info)) => {
                        data.detail = format!("{} · {} pages", info.format, info.pages.len());
                        if !info.warnings.is_empty() {
                            data.detail.push_str(" · paper artwork unavailable");
                            data.text = info.warnings.join("\n");
                        }
                        data.payload = crate::file_manager::media::PreviewPayload::HandwrittenInfo(
                            Arc::new(info),
                        );
                    }
                    Ok(None) => data = document_preview(&path, token),
                    Err(error) => {
                        if little_clip_core::notebook::has_header(&path, token).unwrap_or(false) {
                            data.text = error;
                        } else {
                            data = document_preview(&path, token);
                        }
                    }
                }
                data
            }
            Source::OfficeSummary(path, revision) => {
                super::super::pdf_strip::summary::load(&path, revision, token)
            }
            Source::PdfPage { path, page, edge } => {
                super::super::pdf_strip::load_page(&path, page, edge, token)
            }
            Source::Midi(path) => {
                let mut data = Data::new(display_path(&path), "MIDI".into(), Icon::Midi);
                match super::super::midi_strip::load(&path, token) {
                    Ok(document) => {
                        data.detail = document.details();
                        data.midi_document = Some(document);
                    }
                    Err(error) => {
                        data.detail = error;
                    }
                }
                data
            }
            Source::MidiRaster {
                document,
                width,
                height,
                colors,
            } => {
                let mut data = Data::new(String::new(), document.details(), Icon::Midi);
                data.image =
                    super::super::midi_strip::render(&document, width, height, &colors, token);
                data.midi_document = Some(document);
                data
            }
            Source::System(path) => super::super::system::load(&path, token),
            Source::Engineering(format, path) => load_engineering(format, &path, token),
            Source::Subtitle(path) => super::super::subtitle_strip::load(&path, token),
            Source::Notebook(path) => super::super::notebook::load(&path, token),
            Source::Multisample(path) => super::super::multisample::load(&path, token),
            Source::Toolpath(path) => super::super::gcode::load(&path, token),
            Source::Embroidery(path) => super::super::embroidery::load_strip(&path, token),
            Source::Eda(path, revision) => {
                super::super::eda::load_listing_scoped(&path, revision, scope, token)
            }
            Source::SpiceArtwork {
                path,
                revision,
                document,
            } => super::super::eda::load_spice_artwork(&path, revision, &document, token),
            Source::SpiceWaveform(path) => super::super::eda::load_scoped(&path, scope, token),
            Source::VcvPatch(path) => super::super::vcv_strip::load(&path, token),
            Source::VcvRaster(request) => request.load(token),
            Source::Minecraft(path, revision) => {
                super::super::minecraft::preview(&path, revision, token)
            }
            Source::Geography(path) => super::super::geography::load(&path, token),
            Source::Spreadsheet(path, revision) => {
                use little_clip_core::geography::trajectory::Trajectory;
                if Trajectory::is_candidate(&path)
                    && super::super::filesystem::check_revision(&path, revision).is_ok()
                    && let Some(trajectory) = trajectory_preview(&path, token)
                    && super::super::filesystem::check_revision(&path, revision).is_ok()
                {
                    trajectory
                } else {
                    super::super::spreadsheet_strip::load(&path, revision, token)
                }
            }
            Source::Database(path) => super::super::database::load(&path, token),
            Source::Calendar(path) => super::super::calendar::load(&path, token),
            Source::Reference(path) => super::super::reference::load(&path, token),
            Source::Canvas(path) => super::super::canvas::load(&path, token),
            Source::Base(path) => super::super::bases::load(&path, token, scope),
            Source::Cartridge(path) => super::super::cartridge::load(&path, token, scope),
            Source::Mail(path) => super::super::mail::load(&path, token),
            Source::Book(path) => super::super::ebook::load(&path, token),
            Source::Font(path) => super::super::font_strip::load(&path, token),
            Source::FontRaster {
                document,
                width,
                height,
                color,
            } => {
                let mut data = Data::new(String::new(), String::new(), Icon::Text);
                data.image =
                    super::super::font_strip::render(&document, width, height, color, token);
                data
            }
            Source::Binary(path) => {
                if let Some(document) = super::super::multisample::read_if_identified(&path, token)
                {
                    super::super::multisample::preview(document)
                } else {
                    super::super::binary_strip::load(&path, token)
                }
            }
            Source::BinaryRaster {
                document,
                width,
                height,
            } => {
                let mut data = Data::new(String::new(), String::new(), Icon::Text);
                data.image = super::super::binary_strip::render(&document, width, height, token);
                data
            }
            Source::Text(path) => document_preview(&path, token),
            Source::Markdown { source, line } => {
                super::super::markdown_hover::load(source, line, token)
            }
            Source::TextRaster {
                document,
                width,
                height,
                colors,
            } => {
                let mut data = Data::new(String::new(), String::new(), Icon::Text);
                data.image =
                    super::super::text_strip::render(&document, width, height, colors, token);
                data.document = Some(document);
                data
            }
        }
    }
}

pub(in crate::file_manager) use super::super::media::PreviewData as Data;

pub(in crate::file_manager) struct Ready {
    cpu_bytes: usize,
    pub data: Data,
    pub texture: Option<egui::TextureHandle>,
    pub spectrum_texture: Option<egui::TextureHandle>,
    pub hash_textures: [Option<egui::TextureHandle>; 2],
}

impl Ready {
    /// Charge nested buffers once, after any CPU-only images were released.
    pub(in crate::file_manager) fn new(data: Data) -> Self {
        Self {
            cpu_bytes: data.buffer_bytes(),
            data,
            texture: None,
            spectrum_texture: None,
            hash_textures: [None, None],
        }
    }
}

/// Drives frame-timed GPU texture updates for an animated hover preview.
#[derive(Default)]
pub(in crate::file_manager) struct AnimatedTexture {
    key: Option<uuid::Uuid>,
    started_at: Option<std::time::Instant>,
    frame_index: usize,
    texture: Option<egui::TextureHandle>,
}

impl AnimatedTexture {
    pub fn clear(&mut self) {
        self.key = None;
        self.started_at = None;
        self.frame_index = 0;
        self.texture = None;
    }

    pub fn poll(
        &mut self,
        ctx: &egui::Context,
        id: uuid::Uuid,
        ready: Option<&Ready>,
        active: bool,
    ) {
        let Some(frames) = active
            .then_some(ready)
            .flatten()
            .and_then(|ready| ready.data.animated_frames.as_ref())
        else {
            self.clear();
            return;
        };
        if self.key != Some(id) {
            self.key = Some(id);
            self.started_at = Some(std::time::Instant::now());
            self.frame_index = 0;
            self.texture = None;
        }
        let elapsed = self
            .started_at
            .get_or_insert_with(std::time::Instant::now)
            .elapsed();
        let (next_index, remaining) = frames.frame_at(elapsed);
        if self.texture.is_none() || self.frame_index != next_index {
            self.frame_index = next_index;
            let frame = &frames.frames[next_index].image;
            let color_image = egui::ColorImage::from_rgba_premultiplied(
                [frame.width as usize, frame.height as usize],
                &frame.premultiplied_rgba,
            );
            if let Some(texture) = &mut self.texture {
                texture.set(color_image, egui::TextureOptions::LINEAR);
            } else {
                self.texture = Some(ctx.load_texture(
                    format!("animated_hover:{id}"),
                    color_image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
        if !remaining.is_zero() {
            ctx.request_repaint_after(remaining);
        }
    }

    pub fn texture(&self) -> Option<&egui::TextureHandle> {
        self.texture.as_ref()
    }
}

/// One raster hover job, replaced when its source, position, or size changes.
#[derive(Default)]
pub(in crate::file_manager) struct HoverRaster {
    cache: Previews,
    key: Option<(uuid::Uuid, usize, u32, uuid::Uuid)>,
    seen: bool,
}
impl HoverRaster {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        self.cache.poll(ctx);
    }
    pub fn retain(&mut self, keep: impl Fn(uuid::Uuid) -> bool) -> bool {
        let retired = !self.seen || self.key.is_some_and(|(source, _, _, _)| !keep(source));
        if retired {
            self.clear();
        }
        self.seen = false;
        retired
    }
    pub fn request(
        &mut self,
        identity: uuid::Uuid,
        position: usize,
        edge: u32,
        source: Source,
    ) -> Option<&Ready> {
        self.request_with(identity, position, edge, |_| source)
    }

    pub fn request_with(
        &mut self,
        identity: uuid::Uuid,
        position: usize,
        edge: u32,
        source: impl FnOnce(uuid::Uuid) -> Source,
    ) -> Option<&Ready> {
        self.seen = true;
        let active = self
            .key
            .filter(|key| key.0 == identity && key.1 == position);
        let id = active.map_or_else(uuid::Uuid::new_v4, |key| key.3);
        if active.is_none_or(|key| key.2 != edge) {
            // Clearing the old receiver retires its result while keeping the
            // seed for an ongoing hover stable across raster sizes.
            self.cache.clear();
            self.key = Some((identity, position, edge, id));
        }
        if self.cache.needs(id) {
            self.cache.request(id, source(id));
        }
        self.cache.get(id)
    }
}
enum Prepared {
    Complete(Box<Data>),
    Camera(CameraDetails),
    Board(PathBuf, u64, Duration),
    Highlight(PathBuf, text_strip::Highlight, Duration),
}

enum Delivery {
    Initial(JobReceiver<Prepared>),
    Waiting(Option<NextPass>),
    Final(JobReceiver<Data>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RequestMode {
    First,
    Upgrade,
    Immediate,
}

struct Pending {
    response_deadline: Option<std::time::Instant>,
    executor: &'static BackgroundJobs,
    ticket: Option<JobTicket>,
    receiver: Delivery,
    progress: Option<mpsc::Receiver<Data>>,
    cancelled: Arc<AtomicBool>,
}
impl Pending {
    fn submit(
        source: Source,
        mode: RequestMode,
        (executor, limit, deadline): (&'static BackgroundJobs, usize, u64),
    ) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let response_deadline = source
            .response_timeout(deadline)
            .map(|timeout| std::time::Instant::now() + timeout);
        let deadline = Duration::from_secs(deadline);
        if mode == RequestMode::Upgrade {
            // Defer even the read guard. The old texture stays usable while
            // later rows in this paint ask for their first preview.
            let next = NextPass::new(
                executor,
                limit.min(PREVIEW_WORKERS),
                deadline,
                move |token| source.load(token),
            );
            return Self {
                response_deadline,
                executor,
                ticket: None,
                receiver: Delivery::Waiting(Some(next)),
                progress: None,
                cancelled,
            };
        }
        let token = cancelled.clone();
        let refresh = mode == RequestMode::Immediate;
        // A search context must validate the complete read before exposing
        // any content. Refreshes keep their previous complete result.
        let mut progress = None;
        let mut progress_sender = || {
            let (tx, rx) = mpsc::sync_channel(1);
            progress = Some(rx);
            tx
        };
        let (ticket, receiver) = match source {
            Source::Music(path, false) if !refresh => {
                let tx = progress_sender();
                let (ticket, receiver) = executor.submit(deadline, move || {
                    super::super::music::preview::load_waveform(&path, &token, tx)
                });
                (ticket, Delivery::Final(receiver))
            }
            Source::Photo { path, revision }
                if !refresh && little_clip_core::raw_image::is_raw_image_path(&path) =>
            {
                let tx = progress_sender();
                let (ticket, receiver) = executor.submit(deadline, move || {
                    Prepared::Camera(CameraDetails::prepare(path, revision, &token, tx, deadline))
                });
                (ticket, Delivery::Initial(receiver))
            }
            Source::Eda(path, revision)
                if !refresh && little_clip_core::eda::has_routing_preview(&path) =>
            {
                let tx = progress_sender();
                let (ticket, receiver) = executor.submit(deadline, move || {
                    prepare_board(path, revision, &token, tx, deadline)
                });
                (ticket, Delivery::Initial(receiver))
            }
            Source::Text(path) if !refresh => {
                let tx = progress_sender();
                let (ticket, receiver) =
                    executor.submit(deadline, move || prepare_text(path, &token, tx, deadline));
                (ticket, Delivery::Initial(receiver))
            }
            source => {
                let (ticket, receiver) = executor.submit(deadline, move || source.load(&token));
                (ticket, Delivery::Final(receiver))
            }
        };
        Self {
            response_deadline,
            executor,
            ticket: Some(ticket),
            receiver,
            progress,
            cancelled,
        }
    }

    fn expired(&self) -> bool {
        self.response_deadline
            .is_some_and(|deadline| std::time::Instant::now() >= deadline)
    }

    fn poll(&mut self) -> Option<Result<Data, JobError>> {
        use super::super::preview_job::poll;
        let initial = match &self.receiver {
            Delivery::Waiting(_) => return self.expired().then_some(Err(JobError::TimedOut)),
            Delivery::Final(receiver) => return poll(receiver, self.response_deadline),
            Delivery::Initial(receiver) => match poll(receiver, self.response_deadline)? {
                Ok(prepared) => prepared,
                Err(error) => return Some(Err(error)),
            },
        };
        let next = match initial {
            Prepared::Complete(data) => return Some(Ok(*data)),
            Prepared::Camera(details) => {
                let (pool, slots) = if details.may_develop() {
                    (priority::sensor(), 1)
                } else {
                    (self.executor, PREVIEW_WORKERS)
                };
                NextPass::new(pool, slots, details.remaining(), move |token| {
                    details.finish(token)
                })
            }
            Prepared::Board(path, revision, remaining) => {
                NextPass::new(self.executor, PREVIEW_WORKERS, remaining, move |token| {
                    super::super::eda::load_listing(&path, revision, token)
                })
            }
            Prepared::Highlight(path, work, remaining) => {
                NextPass::new(priority::colors(), VISIBLE_BURST, remaining, move |token| {
                    text_data(&path, work.finish(token), token)
                })
            }
        };
        self.receiver = Delivery::Waiting(Some(next));
        None
    }
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        if let Some(ticket) = &self.ticket {
            ticket.cancel();
        }
    }
}

#[derive(Default)]
pub(in crate::file_manager) struct Previews {
    ready: BTreeMap<uuid::Uuid, Ready>,
    pending: BTreeMap<uuid::Uuid, Pending>,
    drop_cpu_images: BTreeSet<uuid::Uuid>,
    last_used: BTreeMap<uuid::Uuid, u64>,
    access_tick: u64,
    // First pages use the photo workers but live in the paginated row cache.
    pub(in crate::file_manager) first_pages: usize,
    budget: Option<(usize, usize)>,
    #[cfg(test)]
    test_completed: Vec<(uuid::Uuid, Result<Data, JobError>)>,
}

const DEFAULT_BUDGET: (usize, usize) = (512, 128 * 1024 * 1024);

/// egui accounts for the base texture. Each additional level halves both
/// dimensions, keeping the shorter side at least one texel for narrow rows.
fn diagram_mipmap_bytes([mut width, mut height]: [usize; 2]) -> usize {
    let mut total = 0usize;
    while width > 1 || height > 1 {
        width = (width / 2).max(1);
        height = (height / 2).max(1);
        total = total.saturating_add(width.saturating_mul(height).saturating_mul(4));
    }
    total
}

fn retained_bytes(ready: &Ready) -> usize {
    let handle_bytes =
        |h: &Option<egui::TextureHandle>| h.as_ref().map_or(0, egui::TextureHandle::byte_size);
    let mipmaps = ready
        .texture
        .as_ref()
        .filter(|_| ready.data.rendered_diagram)
        .map_or(0, |t| diagram_mipmap_bytes(t.resolution()));
    ready.cpu_bytes
        + handle_bytes(&ready.texture)
        + mipmaps
        + handle_bytes(&ready.spectrum_texture)
        + ready.hash_textures.iter().map(handle_bytes).sum::<usize>()
}

impl Previews {
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }
    pub fn is_pending(&self, id: uuid::Uuid) -> bool {
        self.pending.contains_key(&id)
    }
    #[cfg(test)]
    pub fn set_budget(&mut self, max_entries: usize, max_bytes: usize) {
        self.budget = Some((max_entries, max_bytes));
    }
    pub fn touch(&mut self, id: uuid::Uuid) {
        if self.ready.contains_key(&id) {
            self.access_tick = self.access_tick.wrapping_add(1);
            self.last_used.insert(id, self.access_tick);
        }
    }
    pub fn evict_to_budget(&mut self) -> Vec<uuid::Uuid> {
        let (max_entries, max_bytes) = self.budget.unwrap_or(DEFAULT_BUDGET);
        let mut total_bytes: usize = self.ready.values().map(retained_bytes).sum();
        let mut evicted = Vec::new();
        while self.ready.len() > max_entries || (total_bytes > max_bytes && !self.ready.is_empty())
        {
            let oldest = self
                .ready
                .keys()
                .min_by_key(|id| self.last_used.get(id).copied().unwrap_or(0))
                .copied();
            let Some(id) = oldest else {
                break;
            };
            if let Some(removed) = self.ready.remove(&id) {
                total_bytes = total_bytes.saturating_sub(retained_bytes(&removed));
                self.last_used.remove(&id);
                evicted.push(id);
            }
        }
        evicted
    }
    pub fn needs(&self, id: uuid::Uuid) -> bool {
        !self.pending.contains_key(&id) && !self.ready.contains_key(&id)
    }
    pub fn clear(&mut self) {
        self.ready.clear();
        self.pending.clear();
        self.drop_cpu_images.clear();
        self.first_pages = 0;
        self.last_used.clear();
    }
    pub fn invalidate(&mut self, id: uuid::Uuid) {
        self.ready.remove(&id);
        self.pending.remove(&id);
        self.drop_cpu_images.remove(&id);
        self.last_used.remove(&id);
    }

    pub fn retain(&mut self, ids: &BTreeSet<uuid::Uuid>) {
        self.retain_with_ready(ids, |_| false);
    }

    pub fn retain_with_ready(
        &mut self,
        visible: &BTreeSet<uuid::Uuid>,
        keep_ready: impl Fn(uuid::Uuid) -> bool,
    ) {
        self.ready.retain(|id, _| {
            visible.contains(id)
                || keep_ready(*id) && !self.pending.get(id).is_some_and(|p| p.progress.is_some())
        });
        self.last_used.retain(|id, _| self.ready.contains_key(id));
        self.pending.retain(|id, _| visible.contains(id));
        self.drop_cpu_images
            .retain(|id| self.pending.contains_key(id));
        self.resume_visible();
    }

    pub fn get(&self, id: uuid::Uuid) -> Option<&Ready> {
        self.ready.get(&id)
    }

    pub fn request(&mut self, id: uuid::Uuid, source: Source) -> bool {
        self.start(id, source, RequestMode::First)
    }

    // Leave the last quarter of a busy music pool available for quick
    // waveform passes. All passes still share the same admission limit.
    pub fn music_busy(&self) -> bool {
        let workers = music_preview_workers();
        workers > 1 && self.pending_on(music_preview_jobs()) >= workers * 3 / 4
    }

    pub fn refresh(&mut self, id: uuid::Uuid, source: Source) -> bool {
        self.start(id, source, RequestMode::Upgrade)
    }

    /// Periodic observations and passes already nominated after painting.
    pub fn refresh_now(&mut self, id: uuid::Uuid, source: Source) -> bool {
        self.start(id, source, RequestMode::Immediate)
    }

    pub fn request_spice_artwork(
        &mut self,
        id: uuid::Uuid,
        entry: &super::super::filesystem::Entry,
        context: &super::super::search::PreviewContext,
    ) {
        if !self.pending.contains_key(&id)
            && let Some(document) = self
                .ready
                .get(&id)
                .and_then(|r| r.data.spice_layout.clone())
        {
            let source = Source::SpiceArtwork {
                path: entry.path.clone(),
                revision: entry.revision,
                document,
            };
            self.refresh(id, source.checked(&entry.path, context));
        }
    }
    fn start(&mut self, id: uuid::Uuid, source: Source, mode: RequestMode) -> bool {
        let ready = self.ready.contains_key(&id);
        if self.pending.contains_key(&id) || (ready && mode == RequestMode::First) {
            return false;
        }
        // Gallery requests can nominate an upgrade for a new or evicted row.
        let mode = if ready { mode } else { RequestMode::First };
        let execution @ (executor, limit, _) = if mode != RequestMode::First && source.raw_photo() {
            (priority::sensor(), VISIBLE_BURST, 30)
        } else {
            source.execution()
        };
        if !self.admit(executor, limit, mode == RequestMode::Upgrade) {
            return false;
        }
        if source.is_gallery() {
            self.drop_cpu_images.insert(id);
        } else {
            self.drop_cpu_images.remove(&id);
        }
        self.pending
            .insert(id, Pending::submit(source, mode, execution));
        true
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        self.poll_evicting(ctx).0
    }

    pub fn poll_evicting(&mut self, ctx: &egui::Context) -> (bool, Vec<uuid::Uuid>) {
        // Hosts without a visible-set pass still advance on the next poll.
        self.resume_visible();
        let mut completed = Vec::new();
        self.pending.retain(|id, pending| {
            let result = match pending.poll() {
                Some(Err(JobError::QueueFull)) => {
                    if pending.progress.is_some() {
                        self.ready.remove(id);
                        self.last_used.remove(id);
                    }
                    ctx.request_repaint();
                    return false;
                }
                Some(result) => result,
                None => {
                    if let Some(rx) = &pending.progress
                        && let Ok(interim) = rx.try_recv()
                    {
                        completed.push((*id, Ok(interim)));
                    }
                    return true;
                }
            };
            completed.push((*id, result));
            false
        });
        if !self.pending.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        #[cfg(test)]
        completed.append(&mut self.test_completed);
        let changed = !completed.is_empty();
        for (id, result) in completed {
            self.complete(ctx, id, result);
        }
        let evicted = if changed {
            self.evict_to_budget()
        } else {
            Vec::new()
        };
        (changed, evicted)
    }

    #[cfg(test)]
    pub(in crate::file_manager) fn enqueue_result_for_test(
        &mut self,
        id: uuid::Uuid,
        result: Result<Data, JobError>,
    ) {
        self.test_completed.push((id, result));
    }

    pub(in crate::file_manager) fn complete(
        &mut self,
        ctx: &egui::Context,
        id: uuid::Uuid,
        result: Result<Data, JobError>,
    ) {
        let drop_cpu_image = self.drop_cpu_images.remove(&id);
        if let Err(error) = &result
            && self.keep_spice_summary(id, error)
        {
            ctx.request_repaint();
            return;
        }
        let mut data = result.unwrap_or_else(|error| {
            let mut data = Data::new(
                "Preview unavailable".into(),
                "Retry with Refresh previews".into(),
                Icon::Alert,
            );
            data.text = error.to_string();
            data.transient_error = true;
            data
        });
        if data.system.is_none()
            && let Some(previous) = self.ready.get(&id).and_then(|r| r.data.system.as_ref())
        {
            let mut retained = (**previous).clone();
            retained.last_error = Some(data.detail.clone());
            data.detail = retained.title.clone();
            data.system = Some(Arc::new(retained));
        }
        if let Some((current, previous)) = data.system.as_mut().zip(
            self.ready
                .get(&id)
                .and_then(|ready| ready.data.system.as_ref()),
        ) && current
            .facts
            .iter()
            .any(|fact| fact.retained && fact.observed_generation.is_none())
        {
            Arc::make_mut(current).inherit_retained_provenance(previous);
        }
        let texture = upload_primary(ctx, id, &mut data, drop_cpu_image);
        let spectrum_texture = data.spectrum.as_ref().map(|image| {
            upload_texture(
                ctx,
                format!("music_spectrum_{id}"),
                image,
                egui::TextureOptions::LINEAR,
            )
        });
        let hash_textures = std::array::from_fn(|index| {
            data.photo.as_ref()?.hash_art[index].as_ref().map(|image| {
                upload_texture(
                    ctx,
                    format!("image_hash_{id}_{index}"),
                    image,
                    if index == 1 {
                        egui::TextureOptions::NEAREST
                    } else {
                        egui::TextureOptions::LINEAR
                    },
                )
            })
        });
        self.ready.insert(
            id,
            Ready {
                texture,
                hash_textures,
                spectrum_texture,
                ..Ready::new(data)
            },
        );
        self.touch(id);
        ctx.request_repaint();
    }

    fn keep_spice_summary(&mut self, id: uuid::Uuid, error: &JobError) -> bool {
        let Some(ready) = self.ready.get_mut(&id) else {
            return false;
        };
        if ready.data.spice_layout.take().is_none() {
            return false;
        }
        let label = if matches!(error, JobError::TimedOut) {
            "Schematic timed out"
        } else {
            "Schematic unavailable"
        };
        super::super::eda::spice_artwork_notice(&mut ready.data, label, &error.to_string());
        ready.cpu_bytes = ready.data.buffer_bytes();
        true
    }
}

fn upload_primary(
    ctx: &egui::Context,
    id: uuid::Uuid,
    data: &mut Data,
    drop_cpu_image: bool,
) -> Option<egui::TextureHandle> {
    let terrain = data.minecraft_terrain.take();
    let options = if terrain.is_some() {
        egui::TextureOptions {
            magnification: egui::TextureFilter::Nearest,
            ..egui::TextureOptions::LINEAR
        }
    } else if data.rendered_diagram {
        // The same drawing supplies a very small row and a large hover.
        egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear))
    } else if data.document.is_some() || data.midi_document.is_some() {
        egui::TextureOptions::NEAREST
    } else {
        egui::TextureOptions::LINEAR
    };
    let texture = terrain
        .as_ref()
        .or(data.image.as_ref())
        .map(|image| upload_texture(ctx, format!("shelf_preview_{id}"), image, options));
    use super::super::media::PreviewPayload;
    // Both diagram sections and the hover draw from the mipmapped texture.
    // Keeping a second full raster can evict still-visible drawings.
    let texture_only = data.rendered_diagram
        || matches!(
            data.payload,
            PreviewPayload::Embroidery(_) | PreviewPayload::Reference(_)
        );
    if (drop_cpu_image || texture_only) && texture.is_some() {
        // Only the uploaded GPU texture is needed; release duplicate CPU RGBA bytes.
        data.image = None;
    }
    texture
}

pub(in crate::file_manager) fn upload_texture(
    ctx: &egui::Context,
    name: impl Into<String>,
    image: &ImageThumbnail,
    options: egui::TextureOptions,
) -> egui::TextureHandle {
    ctx.load_texture(
        name,
        clip_ui::fit_texture(
            ctx,
            egui::ColorImage::from_rgba_premultiplied(
                [image.width as usize, image.height as usize],
                &image.premultiplied_rgba,
            ),
        ),
        options,
    )
}

fn text_preview_jobs() -> &'static BackgroundJobs {
    static JOBS: std::sync::LazyLock<BackgroundJobs> =
        std::sync::LazyLock::new(|| BackgroundJobs::new(PREVIEW_WORKERS, VISIBLE_BURST));
    &JOBS
}

pub(in crate::file_manager) fn gallery_preview_jobs() -> &'static BackgroundJobs {
    static JOBS: std::sync::LazyLock<BackgroundJobs> =
        std::sync::LazyLock::new(|| BackgroundJobs::new(PREVIEW_WORKERS, VISIBLE_BURST));
    &JOBS
}

// Music analysis has its own bounded executor so a folder cannot occupy the
// workers needed for clipboard hydration, viewers, and ordinary file operations.
fn music_preview_workers() -> usize {
    static WORKERS: std::sync::LazyLock<usize> = std::sync::LazyLock::new(|| {
        std::thread::available_parallelism().map_or(1, |n| n.get().min(8))
    });
    *WORKERS
}

fn music_preview_jobs() -> &'static BackgroundJobs {
    static JOBS: std::sync::LazyLock<BackgroundJobs> =
        std::sync::LazyLock::new(|| BackgroundJobs::new(music_preview_workers(), 8));
    &JOBS
}

fn slot_preview(slot: SlotId, expected: uuid::Uuid) -> Data {
    let result = crate::desktop_ipc::request(
        &IpcRequest::GetSlotItem(slot),
        Some(Duration::from_secs(2)),
        16 * 1024 * 1024,
        1024 * 1024,
    );
    match result {
        Ok(IpcResponse::SlotItem(Some(item))) if item.id == expected => item_preview(&item),
        _ => Data::new(
            "Shared preview unavailable".into(),
            "Refresh hands to retry".into(),
            Icon::Alert,
        ),
    }
}

fn item_preview(item: &ClipItem) -> Data {
    let mut data = match &item.payload {
        ClipPayload::Text(text) | ClipPayload::Markdown(text) => {
            text_preview(text.as_bytes(), "Text")
        }
        ClipPayload::Image {
            bytes,
            path,
            mime,
            thumbnail: existing_thumbnail,
            ..
        } => {
            let mut data = Data::new(item.title.clone(), mime.clone(), Icon::Image);
            data.image = existing_thumbnail
                .as_ref()
                .filter(|image| valid_thumbnail(image))
                .cloned();
            if data.image.is_none() {
                data.image = if !bytes.is_empty() {
                    thumbnail(bytes, Some(mime))
                } else {
                    path.as_ref()
                        .and_then(|path| {
                            crate::file_source::read_file_bytes(path, 8 * 1024 * 1024, true, false)
                                .ok()
                        })
                        .and_then(|bytes| thumbnail(&bytes, Some(mime)))
                };
            }
            data
        }
        ClipPayload::AudioRef { waveform, .. } => {
            let mut data = Data::new(item.title.clone(), item.subtitle.clone(), Icon::Audio);
            if let Some(waveform) = waveform {
                data.spectrum = waveform.dadaspec.clone();
                let stride = waveform.ch1_peaks.len().div_ceil(96).max(1);
                data.waveform = waveform
                    .ch1_peaks
                    .chunks(stride)
                    .map(|chunk| {
                        chunk
                            .iter()
                            .copied()
                            .filter(|value| value.is_finite())
                            .fold(0.0f32, f32::max)
                            .clamp(0.0, 1.0)
                    })
                    .take(96)
                    .collect();
                if let Some(colors) = &waveform.spectral_colors {
                    data.waveform_colors = colors
                        .chunks(stride)
                        .take(96)
                        .map(|chunk| {
                            let mut sum = [0_u32; 3];
                            for rgb in chunk {
                                for i in 0..3 {
                                    sum[i] += rgb[i] as u32;
                                }
                            }
                            sum.map(|value| (value / chunk.len() as u32) as u8)
                        })
                        .collect();
                }
            }
            data
        }
        ClipPayload::Animation {
            path,
            thumbnail: image,
            ..
        } => {
            let mut data = file_preview(std::slice::from_ref(path));
            data.icon = Icon::Film;
            data.image = image
                .as_ref()
                .filter(|image| image.width <= 256 && image.height <= 128)
                .and_then(|image| image.frames_jpeg.first())
                .and_then(|bytes| thumbnail(bytes, Some("image/jpeg")))
                .or(data.image);
            data
        }
        ClipPayload::FileBatch(paths) | ClipPayload::MultiImage { paths, .. } => {
            file_preview(paths)
        }
        ClipPayload::Directory(path) => file_preview(std::slice::from_ref(path)),
        ClipPayload::Url(url) => text_preview(url.as_str().as_bytes(), "URL"),
        ClipPayload::Color { hex, .. } => text_preview(hex.as_bytes(), "Color"),
    };
    data.title = item.title.chars().take(120).collect();
    data
}

fn valid_thumbnail(image: &ImageThumbnail) -> bool {
    image.width > 0
        && image.height > 0
        && image.width <= 256
        && image.height <= 128
        && image.premultiplied_rgba.len() == image.width as usize * image.height as usize * 4
}

fn payload_preview(payload: &Payload, scope: CompanionScope, token: &AtomicBool) -> Data {
    match payload {
        Payload::Files { paths, .. } => file_preview_scoped(paths, scope, token),
        Payload::Content(content) if content.mime.starts_with("image/") => {
            let mut data = Data::new(content.default_name(), content.mime.clone(), Icon::Image);
            data.image = thumbnail(&content.bytes, Some(&content.mime));
            data
        }
        Payload::Content(content) if content.mime == "application/pdf" => {
            Data::new(content.default_name(), "PDF document".into(), Icon::Pdf)
        }
        Payload::Content(content) if little_clip_core::document::is_office_mime(&content.mime) => {
            Data::new(content.default_name(), "Office document".into(), Icon::Pdf)
        }
        Payload::Content(content) => text_preview(&content.bytes, &content.extension),
    }
}

fn text_preview(bytes: &[u8], kind: &str) -> Data {
    let prefix = &bytes[..bytes.len().min(2048)];
    let text: String = String::from_utf8_lossy(prefix)
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        .take(240)
        .collect();
    let title = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("Empty text")
        .chars()
        .take(80)
        .collect();
    let mut data = Data::new(title, format!("{kind} · {} bytes", bytes.len()), Icon::Text);
    data.text = text;
    data
}

fn file_preview(paths: &[PathBuf]) -> Data {
    file_preview_scoped(paths, CompanionScope::Local, &AtomicBool::new(false))
}

fn file_preview_scoped(paths: &[PathBuf], scope: CompanionScope, token: &AtomicBool) -> Data {
    let Some(path) = paths.first() else {
        return Data::new("Empty group".into(), String::new(), Icon::Folder);
    };
    let title = display_path(Path::new(path.file_name().unwrap_or_default()));
    let mut data = Data::new(
        title,
        format!(
            "{} file{}",
            paths.len(),
            if paths.len() == 1 { "" } else { "s" }
        ),
        Icon::Folder,
    );
    data.text = paths
        .iter()
        .take(4)
        .map(|path| display_path(Path::new(path.file_name().unwrap_or_default())))
        .collect::<Vec<_>>()
        .join("\n");
    // Shelf summaries are background discovery, rather than explicit file opens.
    if little_clip_core::drives::index_excluded(path) {
        data.detail = "Preview excluded by indexing policy".into();
        return data;
    }
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(_) => {
            data.detail = "Reference unavailable".into();
            data.icon = Icon::Alert;
            return data;
        }
    };
    if metadata.is_dir() {
        if let Ok(entries) = std::fs::read_dir(path) {
            data.text = entries
                .take(4)
                .filter_map(Result::ok)
                .map(|entry| display_path(Path::new(&entry.file_name())))
                .collect::<Vec<_>>()
                .join("\n");
        }
    } else if metadata.is_file() {
        preview_regular_file(path, scope, &mut data, token);
    }
    data
}

fn preview_regular_file(path: &Path, scope: CompanionScope, data: &mut Data, token: &AtomicBool) {
    if little_clip_core::kernel_interface::require_content(path).is_err() {
        data.detail = "Kernel interface reference; contents not captured".into();
        return;
    }
    data.icon = Icon::Text;
    if little_clip_core::brushes::is_brush_file(path) {
        let loaded = super::super::brush_strip::load(path, token);
        data.icon = loaded.icon;
        data.detail = loaded.detail;
        data.image = loaded.image;
    } else if super::super::eda::identified(path, token) {
        let loaded = super::super::eda::load_scoped(path, scope, token);
        data.icon = loaded.icon;
        data.detail = loaded.detail;
        data.image = loaded.image;
    } else if little_clip_core::item::is_image_path(path) {
        data.icon = Icon::Image;
        data.image = crate::file_source::read_file_bytes(path, 8 * 1024 * 1024, true, false)
            .ok()
            .and_then(|bytes| {
                thumbnail(
                    &bytes,
                    Some(&little_clip_core::item::guess_image_mime(path)),
                )
            });
    } else if little_clip_core::audio::is_audio_file(path, token) {
        data.icon = Icon::Audio;
        (data.waveform, data.waveform_colors) = audio_excerpt(path);
        if let Some(metadata) = little_clip_core::audio::read_audio_metadata(path)
            && let Ok(file) = crate::file_source::open_regular_file(path, true)
        {
            data.spectrum = little_clip_core::audio::dadaspec::render_file(
                file,
                path,
                0.0,
                (metadata.duration_ms as f64 / 1000.0).min(15.0),
                300,
                60,
                token,
            )
            .ok();
        }
    } else if little_clip_core::is_video_path(path) {
        data.icon = Icon::Film;
        data.detail = "Video".into();
        data.image = super::super::media::video_preview(path, token);
    } else if little_clip_core::pdf::is_pdf_path(path)
        || little_clip_core::document::is_office_document(path)
    {
        data.icon = Icon::Pdf;
        if let Ok(info) = super::super::pdf_strip::render::info(path, token) {
            data.detail = format!("{} pages", info.page_count);
            data.text = info.title.clone().unwrap_or_default();
            data.payload = crate::file_manager::media::PreviewPayload::PdfInfo(info);
        } else if !token.load(Ordering::Relaxed)
            && little_clip_core::document::is_office_document(path)
            && let Ok(md) = little_clip_core::document::render_to_markdown(path)
        {
            data.icon = Icon::Text;
            data.text = md.lines().take(4).collect::<Vec<_>>().join("\n");
            data.detail = "Document".to_string();
        }
    } else if let Ok(bytes) = crate::file_source::read_file_bytes(path, 2048, false, false)
        && !bytes.contains(&0)
        && std::str::from_utf8(&bytes).is_ok()
    {
        data.text = text_preview(&bytes, "Text").text;
        data.icon = Icon::Text;
    }
}

fn thumbnail(bytes: &[u8], mime: Option<&str>) -> Option<ImageThumbnail> {
    sized_thumbnail(bytes, mime, 128, 80)
}

fn gallery_preview(
    path: &Path,
    revision: u64,
    edge: u32,
    orientation: Option<u8>,
    animate: bool,
    cancelled: &AtomicBool,
) -> Data {
    let mut data = Data::new(display_path(path), "Photo".into(), Icon::Image);
    data.photo_rating = super::super::photo_ratings::load(path).unwrap_or(0);
    if cancelled.load(Ordering::Relaxed) {
        return data;
    }
    let Ok(source) = crate::file_source::FileSource::capture(path) else {
        return data;
    };
    if super::super::filesystem::check_revision(path, revision).is_err() {
        return data;
    }
    // The RAW details and the gallery header share one guarded helper.
    data.photo_metadata =
        super::super::image_strip::photo_metadata(path, &source, 256 * 1024, cancelled);
    if animate
        && super::super::media::is_gif_path(path)
        && let Ok(bytes) = crate::file_source::read_file_bytes(path, 64 * 1024 * 1024, true, true)
        && let Some(((orig_w, orig_h), animated)) =
            super::super::media::decode_animated_gif(&bytes, edge, cancelled)
    {
        data.image = Some(animated.frames[0].image.clone());
        data.animated_frames = Some(Arc::new(animated));
        data.detail = format!("{orig_w} × {orig_h}");
    } else {
        let orientation = orientation.unwrap_or_else(|| {
            super::super::gallery::metadata::probe_cancellable(path, revision, cancelled)
                .map_or(1, |metadata| metadata.orientation)
        });
        data.image = super::super::gallery::thumbnail::load(path, edge, orientation, cancelled);
        if let Some(ref image) = data.image {
            let (mut w, mut h) = crate::file_source::open_regular_file(path, true)
                .ok()
                .and_then(|file| imagesize::reader_size(&mut std::io::BufReader::new(file)).ok())
                .map(|dim| (dim.width, dim.height))
                .unwrap_or((image.width as usize, image.height as usize));
            if (image.width > image.height) != (w > h) {
                std::mem::swap(&mut w, &mut h);
            }
            data.detail = format!("{w} × {h}");
        } else {
            data.detail = "Preview unavailable; open in Image Studio or externally".into();
        }
    }
    if data.image.is_none() {
        super::super::image_strip::describe_missing_preview(&mut data, path, revision, cancelled);
    }
    if source.check().is_err()
        || super::super::filesystem::check_revision(path, revision).is_err()
        || crate::file_source::FileSource::capture(path).ok().as_ref() != Some(&source)
    {
        data.image = None;
        data.animated_frames = None;
        data.photo_metadata = None;
        data.detail = "Photo changed while loading".into();
    }
    data
}

pub(in crate::file_manager) fn sized_thumbnail(
    bytes: &[u8],
    mime: Option<&str>,
    width: u32,
    height: u32,
) -> Option<ImageThumbnail> {
    ImageThumbnail::generate_with_limits(
        bytes,
        mime,
        width,
        height,
        super::super::media::raster_preview_limits(),
    )
}

fn audio_excerpt(path: &Path) -> (Vec<f32>, Vec<[u8; 3]>) {
    let duration = little_clip_core::audio::read_audio_metadata(path)
        .map_or(0.0, |metadata| metadata.duration_ms as f32 / 1000.0);
    super::super::music::preview::waveform(path, duration, 64, Some(2.0), &AtomicBool::new(false))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagram_mipmaps_charge_only_the_levels_below_the_base_texture() {
        assert_eq!(diagram_mipmap_bytes([1, 1]), 0);
        assert_eq!(diagram_mipmap_bytes([1, 9]), (4 + 2 + 1) * 4);
        assert_eq!(diagram_mipmap_bytes([10, 5]), (5 * 2 + 2 + 1) * 4);
    }

    #[test]
    fn visible_diagrams_fit_the_texture_budget_without_duplicate_cpu_pixels() {
        let ctx = egui::Context::default();
        let mut cache = Previews::default();
        // Ten 64 KiB textures plus their mipmaps fit in 1 MiB.
        cache.set_budget(10, 1 << 20);
        for _ in 0..10 {
            let mut data = Data::new(String::new(), String::new(), Icon::Text);
            data.rendered_diagram = true;
            data.image = Some(little_clip_core::ImageThumbnail {
                width: 128,
                height: 128,
                premultiplied_rgba: vec![255; 128 * 128 * 4],
            });
            let id = uuid::Uuid::new_v4();
            cache.complete(&ctx, id, Ok(data));
            let ready = cache.get(id).unwrap();
            assert_eq!(ready.texture.as_ref().unwrap().resolution(), [128, 128]);
            assert!(ready.data.image.is_none());
        }
        assert!(cache.evict_to_budget().is_empty());
    }

    #[test]
    fn artwork_strip_releases_sheet_copies_and_keeps_the_uploaded_preview() {
        use clip_file_formats::{inspection::Visual, reference::Content};
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../clip-file-formats/tests/fixtures/harbor.afdesign");
        let token = AtomicBool::new(false);
        let sheets = |data: &Data| {
            let Content::Inspection(report) = data.reference().unwrap().as_ref() else {
                panic!()
            };
            let Visual::Artwork(art) = &report.visual else {
                panic!()
            };
            art.previews.len()
        };
        let viewer = Source::Reference(path.clone()).load_scoped(CompanionScope::Local, &token);
        assert!(sheets(&viewer) > 0);
        let data = Source::Reference(path).load(&token);
        assert!(data.image.is_some());
        assert_eq!(sheets(&data), 0);
        let mut cache = Previews::default();
        let id = uuid::Uuid::new_v4();
        cache.complete(&egui::Context::default(), id, Ok(data));
        let ready = cache.get(id).unwrap();
        assert!(ready.texture.is_some());
        assert!(ready.data.image.is_none());
    }

    #[test]
    fn retained_cpu_buffers_count_even_without_a_texture() {
        let ctx = egui::Context::default();
        let id = uuid::Uuid::new_v4();
        let mut previews = Previews::default();
        let mut data = Data::new(String::new(), String::new(), Icon::Text);
        data.waveform = Vec::with_capacity(4096);
        previews.set_budget(512, 4096);
        previews.complete(&ctx, id, Ok(data));
        assert_eq!(previews.evict_to_budget(), vec![id]);
        assert!(previews.needs(id));
    }

    #[test]
    fn trajectory_sources_use_orbit_previews_while_plain_text_keeps_its_summary() {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples");
        let token = AtomicBool::new(false);
        for (file, target) in [
            ("horizons/4-Vesta.txt", "Vesta"),
            ("horizons/Mars-ICRF.json", "Mars"),
            ("solar-system/Mars-ICRF.oem", "Mars"),
            ("solar-system/Mars-ICRF.xml", "Mars"),
            ("solar-system/Example-orbit.csv", "Example-orbit"),
        ] {
            let orbit = Source::Text(examples.join(file)).load(&token);
            assert!(orbit.solar_trajectory, "{file}");
            assert!(orbit.image.is_some(), "{file}");
            assert!(orbit.document.is_none(), "{file}");
            assert!(orbit.detail.contains(target), "{file}");
        }

        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("ordinary.txt");
        std::fs::write(&file, "Some notes on Vesta").unwrap();
        let text = Source::Text(file).load(&token);
        assert!(!text.solar_trajectory);
        assert!(text.document.is_some());
    }

    #[test]
    fn drive_no_index_policy_skips_folder_summaries_but_keeps_explicit_reads() {
        use crate::file_manager::tests::{with_drive_policy, write_drive_policy};
        with_drive_policy(|root| {
            let folder = root.join("removable");
            std::fs::create_dir(&folder).unwrap();
            let path = folder.join("individual.txt");
            std::fs::write(&path, b"explicitly readable").unwrap();
            write_drive_policy(vec![folder.clone()]);
            let data = file_preview(std::slice::from_ref(&folder));
            assert_eq!(data.detail, "Preview excluded by indexing policy");
            assert!(!data.text.contains("individual.txt"));
            assert_eq!(
                crate::file_source::read_file_bytes(&path, 100, false, false).unwrap(),
                b"explicitly readable"
            );
            let listing =
                super::super::super::filesystem::read_directory(&folder, &AtomicBool::new(false))
                    .unwrap();
            assert_eq!(listing.entries.len(), 1);
            write_drive_policy(vec![]);
            assert!(file_preview(&[folder]).text.contains("individual.txt"));
        });
    }

    #[test]
    fn ambiguous_sampler_preview_uses_worker_evidence_and_rejects_protected_aliases() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("instrument.xml");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../little-clip-core/tests/fixtures/multisample/harbor.dspreset"),
            &path,
        )
        .unwrap();
        let token = AtomicBool::new(false);
        assert!(
            Source::Text(path.clone())
                .load(&token)
                .multisample()
                .is_some()
        );
        std::fs::write(&path, "<notes><sample>ordinary XML</sample></notes>").unwrap();
        let ordinary = Source::Text(path).load(&token);
        assert!(ordinary.multisample().is_none());
        assert!(ordinary.document.is_some());
        let protected = directory.path().join("protected.xml");
        std::os::unix::fs::symlink("/dev/zero", &protected).unwrap();
        let rejected = Source::Text(protected).load(&token);
        assert!(rejected.multisample().is_none());
        assert!(rejected.document.is_none());
    }

    #[test]
    fn row_completion_preserves_retained_fact_provenance_without_cloning_healthy_snapshots() {
        let ctx = egui::Context::default();
        let id = uuid::Uuid::new_v4();
        let mut previews = Previews::default();
        let previous = super::super::super::system::retained_provenance_fixture();
        let previous = Arc::new(previous);
        let mut data = Data::new("system".into(), "".into(), Icon::Text);
        data.system = Some(previous.clone());
        previews.complete(&ctx, id, Ok(data));
        assert!(Arc::ptr_eq(
            previews.get(id).unwrap().data.system.as_ref().unwrap(),
            &previous
        ));

        let mut retained = (*previous).clone();
        retained.facts[0].retained = true;
        retained.facts[0].observed_generation = None;
        retained.facts[0].error = Some("refresh failed".into());
        let retained = Arc::new(retained);
        let mut data = Data::new("system".into(), "".into(), Icon::Text);
        data.system = Some(retained.clone());
        previews.complete(&ctx, id, Ok(data));
        let current = previews.get(id).unwrap().data.system.as_ref().unwrap();
        assert_eq!(current.facts[0].observed_generation, Some(40));
        assert_eq!(current.facts[0].observed_ms, 123_000);
        assert!(current.facts[0].retained);
        assert_eq!(current.facts[0].error.as_deref(), Some("refresh failed"));
        assert_eq!(retained.facts[0].observed_generation, None);
    }

    #[test]
    fn parallel_media_admission_is_bounded_and_retirement_cancels_every_job() {
        let dir = tempfile::tempdir().unwrap();
        let text = dir.path().join("notes.txt");
        std::fs::write(&text, "example\n").unwrap();
        let document =
            super::super::super::text_strip::load(&text, &AtomicBool::new(false)).unwrap();
        let cases = [
            (
                Source::Music(dir.path().join("missing.wav"), false),
                music_preview_workers(),
            ),
            (Source::Text(text), VISIBLE_BURST),
            (
                Source::Payload(Payload::Files {
                    paths: vec![dir.path().join("missing.mp4")],
                    cut: false,
                }),
                VISIBLE_BURST,
            ),
            (
                Source::TextRaster {
                    document,
                    width: 20,
                    height: 20,
                    colors: [[200; 3]; 9],
                },
                VISIBLE_BURST,
            ),
        ];
        for (source, limit) in cases {
            let mut previews = Previews::default();
            for _ in 0..16 {
                previews.request(uuid::Uuid::new_v4(), source.clone());
            }
            assert_eq!(previews.pending.len(), limit);
            let cancellation: Vec<_> = previews
                .pending
                .values()
                .map(|pending| pending.cancelled.clone())
                .collect();
            previews.retain(&BTreeSet::new());
            assert!(previews.pending.is_empty());
            assert!(
                cancellation
                    .iter()
                    .all(|token| token.load(Ordering::Relaxed))
            );
            previews.poll(&egui::Context::default());
            assert!(previews.ready.is_empty());
        }
    }

    #[test]
    fn retired_preview_cannot_publish_a_stale_completion() {
        let ctx = egui::Context::default();
        let mut previews = Previews::default();
        let old = uuid::Uuid::new_v4();
        previews.request(
            old,
            Source::Payload(Payload::Content(
                super::super::super::content::Content::capture(b"old".to_vec(), "text/plain")
                    .unwrap(),
            )),
        );
        previews.retain(&BTreeSet::new());
        assert!(previews.pending.is_empty());
        previews.poll(&ctx);
        assert!(previews.get(old).is_none());
        let current = uuid::Uuid::new_v4();
        previews.request(
            current,
            Source::Payload(Payload::Content(
                super::super::super::content::Content::capture(b"current".to_vec(), "text/plain")
                    .unwrap(),
            )),
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !previews.pending.is_empty() {
            previews.poll(&ctx);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(previews.get(current).unwrap().data.text, "current");
        previews.invalidate(current);
        assert!(previews.get(current).is_none());
        assert!(previews.needs(current));
    }

    #[test]
    fn listing_previews_bound_rasters_and_text_excerpts() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("thumbnail.png");
        image::RgbaImage::from_pixel(640, 480, image::Rgba([20, 40, 80, 255]))
            .save(&image)
            .unwrap();
        let data = file_preview(&[image]);
        let thumbnail = data.image.unwrap();
        assert!(thumbnail.width <= 128 && thumbnail.height <= 80);
        assert!(thumbnail.premultiplied_rgba.len() <= 128 * 80 * 4);
        let text = dir.path().join("long.txt");
        std::fs::write(&text, "visible excerpt\n".repeat(100_000)).unwrap();
        let data = file_preview(&[text]);
        assert!(data.text.starts_with("visible excerpt"));
        assert!(data.text.len() <= 2048);
    }
}

#[cfg(test)]
mod gallery_completion_tests {
    use super::*;

    #[test]
    fn spice_artwork_timeout_preserves_counts_and_cancels_late_artwork() {
        use little_clip_core::eda::spice::SpiceNetlistDocument;
        let ctx = egui::Context::default();
        let mut previews = Previews::default();
        let id = uuid::Uuid::new_v4();
        let path = PathBuf::from("divider.cir");
        let document = Arc::new(
            SpiceNetlistDocument::parse(
                &path,
                b"Divider\nR1 out 0 1k\n.end\n",
                &AtomicBool::new(false),
            )
            .unwrap(),
        );
        let summary = document.strip_summary();
        let mut data = Data::new(String::new(), summary.detail.clone(), Icon::Code);
        data.spice_layout = Some(document.clone());
        data.payload = crate::file_manager::media::PreviewPayload::Eda(Arc::new(summary));
        previews.complete(&ctx, id, Ok(data));
        assert!(previews.refresh(
            id,
            Source::SpiceArtwork {
                path,
                revision: 0,
                document,
            }
        ));
        let pending = previews.pending.get_mut(&id).unwrap();
        let cancelled = pending.cancelled.clone();
        let deadline = pending.response_deadline.as_mut().unwrap();
        assert!(
            deadline.saturating_duration_since(std::time::Instant::now())
                <= Duration::from_secs(10)
        );
        *deadline = std::time::Instant::now();
        previews.resume_visible();
        assert!(previews.pending[&id].ticket.is_none());
        previews.poll(&ctx);
        let ready = previews.get(id).unwrap();
        assert!(ready.data.detail.contains("2 nodes"));
        assert!(
            ready
                .data
                .eda()
                .unwrap()
                .specs
                .contains("Schematic timed out")
        );
        assert!(ready.data.spice_layout.is_none());
        assert!(cancelled.load(Ordering::Relaxed));
        assert!(ready.texture.is_none());
    }

    #[test]
    fn provisional_waveform_never_replaces_tags_or_survives_retirement() {
        let ctx = egui::Context::default();
        let mut previews = Previews::default();
        let executor = BackgroundJobs::new(1, 4);
        let id = uuid::Uuid::new_v4();
        for retire in [true, false] {
            let (ticket, _) = executor.submit(Duration::from_secs(1), || ());
            let (final_tx, receiver) = mpsc::channel();
            let (tx, rx) = mpsc::sync_channel(1);
            previews.pending.insert(
                id,
                Pending {
                    response_deadline: None,
                    ticket: Some(ticket),
                    receiver: Delivery::Final(receiver),
                    progress: Some(rx),
                    cancelled: Arc::new(AtomicBool::new(false)),
                    executor: BackgroundJobs::global(),
                },
            );
            let mut wave = Data::new("track".into(), String::new(), Icon::Audio);
            wave.waveform = vec![0.5, 0.8];
            tx.send(wave).unwrap();
            assert!(previews.poll(&ctx));
            assert!(previews.is_pending(id));
            assert_eq!(previews.get(id).unwrap().data.waveform, [0.5, 0.8]);
            if retire {
                previews.retain_with_ready(&BTreeSet::new(), |_| true);
                assert!(previews.needs(id));
                assert!(
                    final_tx
                        .send(Ok(Data::new("old".into(), String::new(), Icon::Audio)))
                        .is_err()
                );
            } else {
                final_tx
                    .send(Ok(Data::new("tagged".into(), String::new(), Icon::Audio)))
                    .unwrap();
                assert!(previews.poll(&ctx));
                assert!(!previews.is_pending(id));
                assert_eq!(previews.get(id).unwrap().data.title, "tagged");
            }
        }
    }

    #[test]
    fn parallel_thumbnail_completions_keep_identity_and_retirement_changes_priority() {
        let ctx = egui::Context::default();
        let executor = BackgroundJobs::new(1, 8);
        let mut previews = Previews::default();
        let ids = [
            uuid::Uuid::new_v4(),
            uuid::Uuid::new_v4(),
            uuid::Uuid::new_v4(),
        ];
        let mut senders = Vec::new();
        for id in ids {
            let (ticket, _) = executor.submit(Duration::from_secs(1), || ());
            let (sender, receiver) = mpsc::channel();
            previews.pending.insert(
                id,
                Pending {
                    response_deadline: None,
                    ticket: Some(ticket),
                    receiver: Delivery::Final(receiver),
                    progress: None,
                    cancelled: Arc::new(AtomicBool::new(false)),
                    executor: BackgroundJobs::global(),
                },
            );
            senders.push(sender);
        }
        senders[2]
            .send(Ok(Data::new("third".into(), "".into(), Icon::Image)))
            .unwrap();
        previews.poll(&ctx);
        assert_eq!(previews.get(ids[2]).unwrap().data.title, "third");
        assert!(previews.get(ids[0]).is_none());
        let obsolete = previews.pending[&ids[0]].cancelled.clone();
        previews.retain(&BTreeSet::from([ids[1], ids[2]]));
        assert!(obsolete.load(Ordering::Relaxed));
        assert!(
            senders[0]
                .send(Ok(Data::new("stale".into(), "".into(), Icon::Image)))
                .is_err()
        );
        senders[1]
            .send(Ok(Data::new("second".into(), "".into(), Icon::Image)))
            .unwrap();
        previews.poll(&ctx);
        assert_eq!(previews.get(ids[1]).unwrap().data.title, "second");
        assert!(previews.get(ids[0]).is_none());
    }
}

fn trajectory_preview(path: &Path, token: &AtomicBool) -> Option<Data> {
    let trajectory =
        little_clip_core::geography::trajectory::Trajectory::read_if_identified(path, token)
            .ok()??;
    let [start, end] = trajectory.range();
    let mut data = Data::new(display_path(path), trajectory.name.clone(), Icon::Globe);
    data.text = format!(
        "{} to {} UTC · {}",
        start.date_naive(),
        end.date_naive(),
        trajectory.source_label()
    );
    data.image = little_clip_render::render_trajectory_thumbnail(&trajectory);
    data.solar_trajectory = true;
    Some(data)
}

fn document_preview(path: &Path, token: &AtomicBool) -> Data {
    other_document(path, token)
        .unwrap_or_else(|| text_data(path, text_strip::load(path, token), token))
}

fn prepare_board(
    path: PathBuf,
    revision: u64,
    token: &AtomicBool,
    progress: mpsc::SyncSender<Data>,
    deadline: Duration,
) -> Prepared {
    let start = std::time::Instant::now();
    if let Some(preview) = super::super::eda::routing_preview(&path, revision, token) {
        let _ = progress.try_send(preview);
        Prepared::Board(path, revision, deadline.saturating_sub(start.elapsed()))
    } else {
        Prepared::Complete(Box::new(super::super::eda::load_listing(
            &path, revision, token,
        )))
    }
}

fn prepare_text(
    path: PathBuf,
    token: &AtomicBool,
    progress: mpsc::SyncSender<Data>,
    budget: Duration,
) -> Prepared {
    let started = std::time::Instant::now();
    let mut data = if let Some(data) = other_document(&path, token) {
        data
    } else {
        match text_strip::read(&path, token, true) {
            Ok((document, Some(work))) => {
                let _ = progress.try_send(text_data(&path, Ok(document), token));
                return Prepared::Highlight(path, work, budget.saturating_sub(started.elapsed()));
            }
            result => text_data(&path, result.map(|(document, _)| document), token),
        }
    };
    super::super::reference::discard_sheet_images(&mut data);
    Prepared::Complete(Box::new(data))
}

fn other_document(path: &Path, token: &AtomicBool) -> Option<Data> {
    if let Some(result) = super::super::reference::identified(path, token, false) {
        return Some(result.unwrap_or_else(|e| Data::new(display_path(path), e, Icon::Alert)));
    }
    if let Some(document) = super::super::multisample::read_if_identified(path, token) {
        return Some(super::super::multisample::preview(document));
    }
    if let Some(data) = trajectory_preview(path, token) {
        return Some(data);
    }
    if little_clip_core::document::is_office_document(path) {
        let mut data = Data::new(display_path(path), "Document".into(), Icon::Pdf);
        preview_regular_file(path, CompanionScope::Local, &mut data, token);
        return Some(data);
    }
    if let Ok(prefix) = crate::file_source::read_file_bytes(path, 8192, false, true) {
        let non_text = prefix
            .iter()
            .any(|&byte| byte == 0 || (byte < 32 && !matches!(byte, b'\n' | b'\r' | b'\t' | 12)));
        if non_text {
            return Some(super::super::binary_strip::load(path, token));
        }
    }
    None
}

fn text_data(
    path: &Path,
    result: Result<Arc<text_strip::Document>, String>,
    token: &AtomicBool,
) -> Data {
    let mut data = Data::new(display_path(path), "Text".into(), Icon::Text);
    match result {
        Ok(document) => {
            if let Some(diagram) = &document.diagram {
                diagram.render(&mut data, token);
            }
            data.document = Some(document);
        }
        Err(error) if error == "Binary file" || error == "Unrecognized non-UTF-8 file" => {
            return super::super::binary_strip::load(path, token);
        }
        Err(error) => data.detail = error,
    }
    data
}

#[cfg(test)]
mod guarded_gallery_tests {
    use super::*;

    #[test]
    fn routed_board_publishes_pixels_and_hands_the_same_revision_to_the_importer() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("trace.cpa");
        std::fs::write(
            &path,
            b"(CADSTARPCB
            (HEADER (FORMAT LAYOUT 2 21) (RESOLUTION (METRIC HUNDREDTH MICRON)))
            (ASSIGNMENTS (LAYERDEFS (LAYER TOP front (ELEC 1))))
            (LAYOUT (BOARD B0 (OUTLINE (PT 0 0)(PT 200000 0)(PT 200000 200000)(PT 0 0)))
              (NET N0 (CONN A B (ROUTE TOP (PT 100000 50000)
               (ROUTEWIDTH 10000)(PT 150000 50000))))))",
        )
        .unwrap();
        let revision = little_clip_core::file_inventory::read_directory(
            folder.path(),
            &AtomicBool::new(false),
        )
        .unwrap()
        .entries[0]
            .revision;
        let source = Source::Eda(path.clone(), revision);
        let execution @ (_, _, deadline) = source.execution();
        let pending = Pending::submit(source, RequestMode::First, execution);
        let Delivery::Initial(receiver) = &pending.receiver else {
            panic!("expected a routing pass");
        };
        let handoff = receiver
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        let Prepared::Board(board, version, remaining) = handoff else {
            panic!("missing deferred import");
        };
        assert_eq!((board, version), (path, revision));
        assert!(remaining <= Duration::from_secs(deadline));
        let early = pending.progress.as_ref().unwrap().try_recv().unwrap();
        assert!(early.image.is_some());
        assert!(early.eda().unwrap().specs.contains("Loading"));
        // Leaving the folder before polling must not start the converter.
        let token = pending.cancelled.clone();
        drop(pending);
        assert!(token.load(Ordering::Relaxed));
    }

    #[test]
    fn source_only_ltspice_listing_omits_local_symbol_geometry() {
        let folder = tempfile::tempdir().unwrap();
        let path = super::super::super::eda::ltspice_companion_fixture(folder.path());
        let cancel = AtomicBool::new(false);
        let revision = super::super::super::filesystem::read_directory(folder.path(), &cancel)
            .unwrap()
            .entries
            .into_iter()
            .find(|entry| entry.path == path)
            .unwrap()
            .revision;
        let source = Source::Eda(path, revision);
        assert_eq!(
            source.clone().load(&cancel).eda().unwrap().specs,
            "LTspice drawing"
        );
        let restricted = source.load_scoped(CompanionScope::SourceOnly, &cancel);
        assert_eq!(
            restricted.eda().unwrap().specs,
            "1 unresolved symbol definitions"
        );
    }

    #[test]
    fn unknown_orientation_uses_source_exif_for_embedded_previews_and_studio() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("oriented.jpg");
        let jpeg = |width, height| {
            let mut bytes = std::io::Cursor::new(Vec::new());
            image::RgbImage::new(width, height)
                .write_to(&mut bytes, image::ImageFormat::Jpeg)
                .unwrap();
            bytes.into_inner()
        };
        let source = jpeg(48, 24);
        let embedded = jpeg(200, 100);
        // TIFF IFD0 specifies Orientation=6. IFD1 references an embedded
        // JPEG with no orientation tag of its own.
        let mut exif = b"Exif\0\0II".to_vec();
        exif.extend_from_slice(&[
            42, 0, 8, 0, 0, 0, 1, 0, 0x12, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 26, 0, 0, 0, 2, 0, 1,
            2, 4, 0, 1, 0, 0, 0, 56, 0, 0, 0, 2, 2, 4, 0, 1, 0, 0, 0,
        ]);
        exif.extend_from_slice(&(embedded.len() as u32).to_le_bytes());
        exif.extend_from_slice(&[0; 4]);
        exif.extend_from_slice(&embedded);
        let mut tagged = vec![0xff, 0xd8, 0xff, 0xe1];
        tagged.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        tagged.extend_from_slice(&exif);
        tagged.extend_from_slice(&source[2..]);
        std::fs::write(&path, tagged).unwrap();

        let cancelled = AtomicBool::new(false);
        let entry = crate::file_manager::filesystem::read_directory(root.path(), &cancelled)
            .unwrap()
            .entries
            .remove(0);
        let strip = Source::StudioPhoto {
            path: path.clone(),
            snapshot: None,
        }
        .load(&cancelled)
        .image
        .unwrap();
        assert_eq!((strip.width, strip.height), (80, 160));
        let identity =
            super::super::super::gallery::thumbnail::load(&path, 128, 1, &cancelled).unwrap();
        assert_eq!((identity.width, identity.height), (128, 64));
        let preview = Source::Gallery {
            path: path.clone(),
            revision: entry.revision,
            edge: 128,
            orientation: None,
            animate: false,
        }
        .load(&cancelled)
        .image
        .unwrap();
        assert_eq!((preview.width, preview.height), (64, 128));
        let editor = crate::image_preview::DecodedImageData::from_path(&path).unwrap();
        let editor = crate::image_preview::ImagePreviewState::from_decoded(
            editor,
            Some(path),
            "EXIF fixture".into(),
            &Default::default(),
        );
        assert_eq!(editor.current_rgba.dimensions(), (24, 48));
    }

    #[test]
    fn gallery_preview_delivers_exif_metadata_without_hilbert_analysis() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("camera.jpg");
        image::RgbImage::new(16, 16).save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        // TIFF Make="XO" (inline ASCII) in a standard JPEG APP1 segment.
        let exif = [
            b'E', b'x', b'i', b'f', 0, 0, b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x0f, 1, 2, 0, 3, 0,
            0, 0, b'X', b'O', 0, 0, 0, 0, 0, 0,
        ];
        let mut tagged = vec![0xff, 0xd8, 0xff, 0xe1, 0, (exif.len() + 2) as u8];
        tagged.extend_from_slice(&exif);
        tagged.extend_from_slice(&bytes[2..]);
        std::fs::write(&path, tagged).unwrap();
        let entry =
            crate::file_manager::filesystem::read_directory(root.path(), &AtomicBool::new(false))
                .unwrap()
                .entries
                .remove(0);
        let data = gallery_preview(
            &path,
            entry.revision,
            128,
            None,
            false,
            &AtomicBool::new(false),
        );
        assert_eq!(data.photo_metadata.unwrap().make.as_deref(), Some("XO"));
        assert!(data.photo.is_none());
    }

    #[test]
    fn gallery_preview_rejects_fifo_without_reading_payload() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("substituted.png");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            tx.send(
                gallery_preview(&path, 0, 128, None, false, &AtomicBool::new(false))
                    .image
                    .is_none(),
            )
            .unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap());
    }
}
