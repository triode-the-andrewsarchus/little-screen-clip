//! One file-backed studio at a time; closing returns to the untouched browser.
use super::document_format::Format;
use crate::{
    audio_preview::AudioPreviewState,
    file_source::FileSource,
    image_preview::{DecodedImageData, ImagePreviewState},
    midi_view::MidiViewerState,
    model3d_view::Model3dViewerState,
    pdf_view::PdfEditorState,
    splat_view::SplatViewerState,
    spreadsheet_view::SpreadsheetViewerState,
};
use clip_file_formats::workflow::Graph;
use clip_studios::diff_view::DiffViewerState;
use egui::{Context, Ui};
use little_clip_core::{AppConfig, BackgroundJobs, JobError, JobTicket, palette::AppPalette};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

mod chrome;
mod comparison;
#[cfg(test)]
mod escape;
mod gallery;
mod rename;
mod video;
pub(super) mod video_audio;

enum Loaded {
    Timeline(Box<clip_studios::arrangement::Opened>),
    Comparison([little_clip_ops::diff::DiffTarget; 2]),
    EngineeringComparison(Box<super::engineering_compare::Viewer>),
    Archive(Box<super::container_preview::archive::Viewer>),
    System(Box<super::system::Document>),
    Font(super::font_strip::viewer::Viewer),
    Notebook(super::notebook::viewer::Viewer),
    Book(super::ebook::Viewer),
    Mail(super::mail::Viewer),
    Calendar(super::calendar::Viewer),
    Reference(Box<super::reference::Viewer>),
    Canvas(Box<super::canvas::Viewer>),
    Base(Box<super::bases::Viewer>),
    Cartridge(Box<super::cartridge::Viewer>),
    Database(super::database::Viewer),
    Geography(Box<super::geography::Viewer>),
    Minecraft(Box<super::minecraft::Viewer>),
    Toolpath(super::gcode::Viewer),
    Brushes(Box<super::brush_strip::Viewer>),
    Embroidery(Box<super::embroidery::Viewer>),
    Eda(Box<super::eda::Viewer>),
    VcvPatch(Box<super::vcv_strip::Viewer>),
    Multisample(Box<super::multisample::Viewer>),
    Image(
        DecodedImageData,
        FileSource,
        Option<Box<super::character_card::Prepared>>,
        Option<Graph>,
    ),
    Audio(Option<little_clip_core::audio::AudioMetadata>, FileSource),
    Text(Box<super::text_editor::TextSession>, Option<Graph>),
    InspectedText(
        Box<super::text_editor::TextSession>,
        Option<Box<super::reference::Viewer>>,
    ),
    Sheet(little_clip_core::presentation::spreadsheet::SpreadsheetData),
    Midi(little_clip_core::presentation::midi::MidiData),
    Handwritten,
    OfficePdf {
        pdf_path: PathBuf,
        workspace: little_clip_core::staging::TemporaryWorkspace,
        original_path: PathBuf,
    },
    Path,
    Signals(Box<super::signal_view::Viewer>),
    Touchstone(Box<super::touchstone_view::Viewer>),
    RfComparison(Box<super::touchstone_view::compare::Viewer>),
    PacketCapture(Box<super::packets_view::Viewer>),
    CanCapture(Box<super::can_view::Viewer>),
    PulseSignals(Box<super::pulse_view::Viewer>),
    Optical(Box<super::optical_view::Viewer>),
    Tags(Box<super::tags_view::Viewer>),
    RadioProgramming(Box<super::radio_view::Viewer>),
    Flowgraph(Box<super::flowgraph_view::Viewer>),
    IqCapture(Box<super::iq_view::Viewer>),
    Video(super::media::VideoMetadata),
    VideoAudio(video_audio::Prepared),
    External,
}
use clip_studios::StudioSession as Studio;
enum ViewerSession {
    Shared(Studio),
    EngineeringComparison(Box<super::engineering_compare::Viewer>),
    Archive(Box<super::container_preview::archive::Viewer>),
    System(Box<super::system::Inspector>),
    Font(super::font_strip::viewer::Viewer),
    Notebook(super::notebook::viewer::Viewer),
    Book(super::ebook::Viewer),
    Mail(super::mail::Viewer),
    Calendar(super::calendar::Viewer),
    Reference(Box<super::reference::Viewer>),
    Canvas(Box<super::canvas::Viewer>),
    Base(Box<super::bases::Viewer>),
    Cartridge(Box<super::cartridge::Viewer>),
    CharacterCard(Box<super::character_card::Viewer>),
    Database(super::database::Viewer),
    Geography(Box<super::geography::Viewer>),
    Minecraft(Box<super::minecraft::Viewer>),
    Toolpath(super::gcode::Viewer),
    Brushes(Box<super::brush_strip::Viewer>),
    Embroidery(Box<super::embroidery::Viewer>),
    Eda(Box<super::eda::Viewer>),
    VcvPatch(Box<super::vcv_strip::Viewer>),
    Multisample(Box<super::multisample::Viewer>),
    Signals(Box<super::signal_view::Viewer>),
    Touchstone(Box<super::touchstone_view::Viewer>),
    RfComparison(Box<super::touchstone_view::compare::Viewer>),
    PacketCapture(Box<super::packets_view::Viewer>),
    CanCapture(Box<super::can_view::Viewer>),
    PulseSignals(Box<super::pulse_view::Viewer>),
    Optical(Box<super::optical_view::Viewer>),
    Tags(Box<super::tags_view::Viewer>),
    RadioProgramming(Box<super::radio_view::Viewer>),
    Flowgraph(Box<super::flowgraph_view::Viewer>),
    IqCapture(Box<super::iq_view::Viewer>),
    Video(Box<video::Video>),
}
struct Loading {
    related: bool,
    response_deadline: Option<std::time::Instant>,
    ticket: JobTicket,
    path: PathBuf,
    receiver: little_clip_core::jobs::JobReceiver<Result<(Loaded, Option<FileSource>), String>>,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl Drop for Loading {
    fn drop(&mut self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.ticket.cancel();
    }
}
type LinkedDocument = (
    clip_studios::text_preview::MarkdownNavigation,
    Option<super::search::SourceGuard>,
);

#[derive(Default)]
pub(super) struct Viewers {
    source: Option<FileSource>,
    source_path: Option<PathBuf>,
    source_request: Option<(
        PathBuf,
        little_clip_core::jobs::JobReceiver<Result<FileSource, String>>,
    )>,
    rename: rename::Rename,
    renamed: Vec<(PathBuf, PathBuf)>,
    pub(super) saved_rating_paths: Vec<PathBuf>,
    close_requested: bool,
    office_preview: bool,
    loading: Option<Loading>,
    pub(super) source_guard: Option<super::search::SourceGuard>,
    pub(super) archive_location: Option<(PathBuf, PathBuf)>,
    pub(super) archive_export_directory: Option<PathBuf>,
    session: Option<ViewerSession>,
    workflow: Option<super::workflow_view::Workflow>,
    inspection: Option<Box<super::reference::Viewer>>,
    show_source: bool,
    path: Option<PathBuf>,
    error: Option<String>,
    pub(super) external_request: Option<super::external::Request>,
    confirm_close: bool,
    pad_audio: bool,
    pad_trim: Option<(f32, f32)>,
    audio_return_saving: bool,
    signal_return_saving: bool,
    audio_result: Option<PathBuf>,
    config: AppConfig,
    gallery: Option<gallery::Collection>,
    video_start_seconds: f64,
    document_start: Option<super::DocumentPosition>,
    system_navigation: Option<super::system::BrowserTarget>,
    linked_document: Option<LinkedDocument>,
    link_back: Option<clip_studios::text_preview::MarkdownNavigation>,
    markdown_asset_context: super::search::PreviewContext,
    pending_navigation_target: Option<LinkedDocument>,
}
impl Viewers {
    pub fn new(config: AppConfig) -> Self {
        Self {
            config,
            ..Self::default()
        }
    }
    pub(super) fn set_markdown_asset_context(&mut self, context: super::search::PreviewContext) {
        if self.markdown_asset_context.replace(&context)
            && let Some(source) = self.source.clone()
        {
            let scope = self.markdown_scope(source);
            if let Some(ViewerSession::Shared(Studio::Text(state))) = &mut self.session {
                state.preview.set_markdown_asset_scope(scope);
            }
        }
    }

    fn markdown_scope(&self, source: FileSource) -> clip_studios::text_preview::MarkdownAssetScope {
        let scope = self
            .markdown_asset_context
            .markdown_asset_scope(source, self.source_guard.as_ref());
        if self.archive_export_directory.is_some() {
            scope.with_authorization(Default::default(), |_| {
                Err("Markdown assets are unavailable in this archive preview".into())
            })
        } else {
            scope
        }
    }

    pub(super) fn video_fullscreen(&self) -> bool {
        matches!(&self.session, Some(ViewerSession::Video(video)) if video.fullscreen())
    }
    pub(super) fn sync_video_timeline(
        &mut self,
        previews: &mut super::video_timeline::Previews,
        ctx: &Context,
    ) {
        let video = match &mut self.session {
            Some(ViewerSession::Video(video)) => Some(video),
            _ => None,
        };
        let path = match &video {
            Some(video) => video.timeline_path(),
            None => self
                .loading
                .as_ref()
                .filter(|loading| matches!(kind(&loading.path), Kind::Video))
                .map(|loading| loading.path.as_path()),
        };
        previews.retain_for_viewer(path);
        previews.poll(ctx);
        let timeline = path.and_then(|path| previews.timeline(path));
        if let Some(video) = video {
            video.set_timeline(timeline);
        }
    }
    pub(super) fn notify_video_copy(&mut self, ctx: &Context, text: &str) {
        if let Some(ViewerSession::Video(video)) = &mut self.session {
            video.notify_copy(ctx, text);
        }
    }
    pub fn active(&self) -> bool {
        self.loading.is_some() || self.session.is_some() || self.error.is_some()
    }
    pub(super) fn external_error(&mut self, error: String) {
        self.error = Some(error);
    }
    pub fn uses_audio(&self) -> bool {
        matches!(
            self.session,
            Some(
                ViewerSession::Shared(Studio::Audio(_))
                    | ViewerSession::Shared(Studio::Timeline(_))
                    | ViewerSession::Shared(Studio::Midi(_))
                    | ViewerSession::Video(_)
                    | ViewerSession::Multisample(_)
            )
        ) || self.loading.as_ref().is_some_and(|l| {
            matches!(
                kind(&l.path),
                Kind::Audio
                    | Kind::Timeline
                    | Kind::Midi
                    | Kind::Video
                    | Kind::Document(Format::Multisample)
            )
        })
    }
    pub fn open_system(&mut self, path: PathBuf) {
        self.open_on(path, true);
    }
    pub(crate) fn open_pad_audio(&mut self, path: PathBuf, trim: (f32, f32)) {
        self.open(path);
        self.pad_audio = true;
        self.pad_trim = Some(trim);
    }
    pub(crate) fn take_audio_result(&mut self) -> Option<PathBuf> {
        self.audio_result.take()
    }

    pub fn open(&mut self, path: PathBuf) {
        self.open_on(path, false);
    }

    pub(super) fn open_pinned_map(&mut self, path: PathBuf, file: std::fs::File) {
        self.open_job(path, false, move |name, cancelled| {
            load_pinned_map(name, file, cancelled)
        });
    }

    pub fn open_poi_folder(&mut self, path: PathBuf) {
        self.open_job(path, false, |source, cancelled| {
            super::geography::Viewer::load_poi_folder(source, cancelled)
                .map(|viewer| (Loaded::Geography(Box::new(viewer)), None))
        });
    }

    pub fn open_location(&mut self, location: &little_clip_core::geography::places::Location) {
        match super::geography::Viewer::from_location(location) {
            Ok(viewer) => self.session = Some(ViewerSession::Geography(Box::new(viewer))),
            Err(error) => self.error = Some(error),
        }
    }
    fn open_on(&mut self, path: PathBuf, system: bool) {
        self.open_mode(path, system, None);
    }
    fn open_mode(
        &mut self,
        path: PathBuf,
        system: bool,
        position: Option<super::DocumentPosition>,
    ) {
        use little_clip_core::eda::CompanionScope;
        let config = self.config.clone();
        let guard = self.source_guard.clone();
        let scope = if guard.is_none()
            && self.archive_location.is_none()
            && self.archive_export_directory.is_none()
        {
            CompanionScope::Local
        } else {
            CompanionScope::SourceOnly
        };
        self.open_job(path, system, move |source, cancel| {
            super::search::SourceGuard::read_checked(guard.as_ref(), cancel, || {
                if system {
                    super::system::collect(source, cancel)
                        .map(|document| (Loaded::System(Box::new(document)), None))
                } else {
                    if matches!(position, Some(super::DocumentPosition::DocumentPackage))
                        && matches!(scope, CompanionScope::Local)
                        && let Ok(root) =
                            little_clip_core::kernel_interface::DocumentResources::in_directory(
                                source,
                            )
                        && let Some(data) =
                            super::reference::package_directory(&root, false, cancel)
                    {
                        let viewer = super::reference::Viewer::from_inspection(data?);
                        return Ok((Loaded::Reference(Box::new(viewer)), None));
                    }
                    let marker = matches!(position, Some(super::DocumentPosition::DocumentPackage))
                        .then(|| super::reference::package_metadata(source))
                        .transpose()?;
                    load_file_session(
                        marker.as_deref().unwrap_or(source),
                        &config,
                        position,
                        scope,
                        cancel,
                    )
                }
            })
        });
    }

    pub(super) fn open_engineering(
        &mut self,
        paths: Vec<PathBuf>,
        action: super::EngineeringAction,
    ) {
        if self.active() {
            return;
        }
        let Some(path) = paths.first().cloned() else {
            return;
        };
        self.source_guard = None;
        self.open_job(path, false, move |_, cancel| {
            let loaded = match action {
                super::EngineeringAction::Compare => Loaded::EngineeringComparison(Box::new(
                    super::engineering_compare::Viewer::load(paths, cancel)?,
                )),
                super::EngineeringAction::Analyze => Loaded::Signals(Box::new(
                    super::signal_view::Viewer::load_sources(paths, cancel)?,
                )),
                super::EngineeringAction::CompareRf => Loaded::RfComparison(Box::new(
                    super::touchstone_view::compare::Viewer::load(paths, cancel)?,
                )),
            };
            Ok((loaded, None))
        });
    }

    fn open_job(
        &mut self,
        path: PathBuf,
        system: bool,
        load: impl FnOnce(
            &Path,
            &std::sync::atomic::AtomicBool,
        ) -> Result<(Loaded, Option<FileSource>), String>
        + Send
        + 'static,
    ) {
        if self.active() {
            return;
        }
        self.start_job(path, system, false, load);
    }

    fn start_job(
        &mut self,
        path: PathBuf,
        system: bool,
        related: bool,
        load: impl FnOnce(
            &Path,
            &std::sync::atomic::AtomicBool,
        ) -> Result<(Loaded, Option<FileSource>), String>
        + Send
        + 'static,
    ) {
        self.video_start_seconds = 0.0;
        self.document_start = None;
        let source = path.clone();
        let executor = if system {
            super::system::jobs()
        } else {
            BackgroundJobs::global()
        };
        let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker = cancelled.clone();
        let (ticket, receiver) =
            executor.submit(Duration::from_secs(120), move || load(&source, &worker));
        self.loading = Some(Loading {
            related,
            response_deadline: system
                .then(|| std::time::Instant::now() + super::system::RESPONSE_DEADLINE),
            cancelled,
            ticket,
            path,
            receiver,
        });
    }

    fn open_requested_companion_link(&mut self) {
        if self.loading.is_some() || self.source_guard.is_some() || self.archive_location.is_some()
        {
            return;
        }
        let Some(ViewerSession::Eda(viewer)) = &mut self.session else {
            return;
        };
        let Some((origin, link)) = viewer.take_companion_link() else {
            return;
        };
        self.error = None;
        self.start_job(
            link.source.path().to_path_buf(),
            false,
            true,
            move |_, cancel| {
                super::eda::Viewer::follow_companion_link(origin, link, cancel)
                    .map(|(viewer, source)| (Loaded::Eda(Box::new(viewer)), Some(source)))
            },
        );
    }
    pub fn open_video_at(&mut self, path: PathBuf, seconds: f64) {
        if self.active() {
            return;
        }
        self.open(path);
        self.video_start_seconds = seconds;
    }
    pub fn open_document_at(&mut self, path: PathBuf, position: super::DocumentPosition) {
        if self.active() {
            return;
        }
        self.open_mode(path, false, Some(position));
        self.document_start = Some(position);
    }
    fn poll(&mut self, ctx: &Context) {
        let Some(loading) = &self.loading else { return };
        let Some(result) = super::preview_job::poll(&loading.receiver, loading.response_deadline)
            .map(|result| {
                result
                    .map_err(|error| error.to_string())
                    .and_then(|result| result)
            })
        else {
            ctx.request_repaint_after(Duration::from_millis(40));
            return;
        };
        let loading = self.loading.take().unwrap();
        if loading.related
            && let Err(error) = result
        {
            self.error = Some(error);
            return;
        }
        let path = loading.path.clone();
        let linked = match self.finish_linked_load(&result) {
            Ok(linked) => linked,
            Err(error) => {
                self.error = Some(error);
                ctx.request_repaint();
                return;
            }
        };
        self.path = Some(path.clone());
        let result = result.map(|(loaded, source)| {
            self.source = source;
            if let Loaded::VideoAudio(audio) = &loaded {
                self.path = Some(audio.source.path().to_path_buf());
                self.source = Some(audio.source.clone());
                self.source_guard = None;
            }
            self.source_path = self.path.clone();
            self.office_preview = matches!(&loaded, Loaded::OfficePdf { .. });
            loaded
        });
        match result {
            Ok(Loaded::External) => {
                self.open_external();
                if self.error.is_none() {
                    self.path = None;
                }
            }
            Ok(mut loaded) => {
                self.show_source = false;
                self.inspection = match &mut loaded {
                    Loaded::InspectedText(_, view) => view.take(),
                    _ => None,
                };
                self.workflow = match &mut loaded {
                    Loaded::Image(_, _, _, graph) | Loaded::Text(_, graph) => {
                        graph.take().map(super::workflow_view::Workflow::new)
                    }
                    _ => None,
                };
                let mut opened = session(
                    loaded,
                    path,
                    &self.config,
                    self.video_start_seconds,
                    self.source_guard
                        .as_ref()
                        .map(super::search::SourceGuard::read_check)
                        .unwrap_or_default(),
                );
                self.configure_session(&mut opened, linked);
                self.session = Some(opened);
            }
            Err(error) => self.error = Some(error),
        }
        match (&mut self.session, self.document_start.take()) {
            (
                Some(ViewerSession::Archive(state)),
                Some(super::DocumentPosition::ArchiveMember(ordinal, _)),
            ) => state.select(ordinal),
            (
                Some(ViewerSession::Notebook(state)),
                Some(super::DocumentPosition::NotebookCell(cell)),
            ) => state.select(cell),
            (
                Some(ViewerSession::Book(state)),
                Some(super::DocumentPosition::BookChapter(index)),
            ) => state.select(index),
            (
                Some(ViewerSession::Mail(state)),
                Some(super::DocumentPosition::MailAttachment(index)),
            ) => state.select(index),
            (
                Some(ViewerSession::Canvas(state)),
                Some(super::DocumentPosition::CanvasNode(index)),
            ) => state.select(index),
            (
                Some(ViewerSession::Calendar(state)),
                Some(super::DocumentPosition::CalendarEvent(index)),
            ) => state.select(index),
            (
                Some(ViewerSession::Database(state)),
                Some(super::DocumentPosition::DatabaseTable(index)),
            ) => state.select(index),
            (
                Some(ViewerSession::Geography(state)),
                Some(super::DocumentPosition::GeographicFeature(index)),
            ) => state.select(index),
            (
                Some(ViewerSession::Shared(Studio::Pdf(state))),
                Some(super::DocumentPosition::PdfPage(page)),
            ) => state.selected_page = Some(page.max(1)),
            (
                Some(ViewerSession::Shared(Studio::Sheet(state))),
                Some(super::DocumentPosition::SpreadsheetSheet(index)),
            ) => {
                if let Some(position) = state
                    .data
                    .sheets
                    .iter()
                    .position(|sheet| sheet.workbook_index == index)
                {
                    state.active_sheet_idx = position;
                }
            }
            (
                Some(ViewerSession::Shared(Studio::Text(state))),
                Some(super::DocumentPosition::TextLine(line)),
            ) => {
                state.preview.view_mode = crate::text_preview::TextViewMode::Raw;
                state.preview.center_on_source_line(line);
            }
            (
                Some(ViewerSession::Toolpath(state)),
                Some(super::DocumentPosition::ToolpathLine(line)),
            ) => state.select_line(line),
            (
                Some(ViewerSession::Multisample(state)),
                Some(super::DocumentPosition::SampleRegion(instrument, region)),
            ) => state.select(instrument, region),
            (Some(ViewerSession::Signals(state)), Some(position)) => state.focus(position),
            (
                Some(ViewerSession::Touchstone(state)),
                Some(super::DocumentPosition::TouchstoneBand {
                    start_hz_bits,
                    end_hz_bits,
                    ..
                }),
            ) => {
                state.focus_band([f64::from_bits(start_hz_bits), f64::from_bits(end_hz_bits)]);
            }
            (
                Some(ViewerSession::PacketCapture(state)),
                Some(super::DocumentPosition::CapturedPacket { ordinal, .. }),
            ) => state.focus_packet(ordinal),
            (
                Some(ViewerSession::CanCapture(state)),
                Some(super::DocumentPosition::CanFrame { ordinal, .. }),
            ) => state.focus_frame(ordinal),
            (
                Some(ViewerSession::PulseSignals(state)),
                Some(super::DocumentPosition::PulseSignal { ordinal, .. }),
            ) => state.focus_signal(ordinal),
            (
                Some(ViewerSession::Tags(state)),
                Some(super::DocumentPosition::TagRecord { ordinal, .. }),
            ) => state.focus_record(ordinal),
            (
                Some(ViewerSession::RadioProgramming(state)),
                Some(super::DocumentPosition::RadioChannel { ordinal, .. }),
            ) => state.focus_channel(ordinal),
            (
                Some(ViewerSession::Flowgraph(state)),
                Some(super::DocumentPosition::FlowgraphBlock { ordinal, .. }),
            ) => state.focus_block(ordinal),
            (
                Some(ViewerSession::IqCapture(state)),
                Some(super::DocumentPosition::IqSamples { first, end, .. }),
            ) => state.focus_samples(first, end),
            (
                Some(ViewerSession::Shared(Studio::Text(state))),
                Some(super::DocumentPosition::SubtitleCue(cue)),
            ) => state.preview.select_subtitle(cue),
            _ => {}
        }
        if let Some(ViewerSession::Shared(Studio::Audio(state))) = &mut self.session
            && let Some((start, end)) = self.pad_trim.take()
        {
            state.selection = Some((start.min(state.duration_sec), end.min(state.duration_sec)));
        }
    }

    fn configure_session(
        &mut self,
        opened: &mut ViewerSession,
        linked: Option<clip_studios::text_preview::MarkdownNavigation>,
    ) {
        let export = self.archive_export_directory.as_ref();
        match opened {
            ViewerSession::Shared(Studio::Text(state)) => {
                if let Some(directory) = export {
                    state.require_save_as(directory);
                }
                if let Some(source) = self.source.clone() {
                    state
                        .preview
                        .set_markdown_asset_scope(self.markdown_scope(source));
                }
                if let Some(target) = linked {
                    state.preview.apply_markdown_navigation(target);
                }
                return;
            }
            ViewerSession::Shared(Studio::Image(state)) if self.gallery.is_some() => {
                state.keep_source_on_save_as();
            }
            ViewerSession::CharacterCard(state) if self.gallery.is_some() => {
                state.keep_source_on_save_as();
            }
            ViewerSession::Shared(Studio::Timeline(state)) => {
                if let Some(directory) = export {
                    state.require_save_as(directory.to_owned());
                }
            }
            ViewerSession::Shared(Studio::Audio(state)) => {
                if let Some(directory) = export {
                    state.save_destination_dir = directory.to_string_lossy().into_owned();
                }
            }
            ViewerSession::Eda(viewer) => {
                let ordinary = self.source_guard.is_none()
                    && self.archive_location.is_none()
                    && export.is_none();
                viewer.enable_companion_links(ordinary);
                viewer.enable_simulation(ordinary);
            }
            _ => {}
        }
        self.link_back = linked.as_ref().and_then(|link| link.previous());
    }

    fn finish_linked_load(
        &mut self,
        result: &Result<(Loaded, Option<FileSource>), String>,
    ) -> Result<Option<clip_studios::text_preview::MarkdownNavigation>, String> {
        let Some((target, guard)) = self.linked_document.take() else {
            return Ok(None);
        };
        let (loaded, _) = result
            .as_ref()
            .map_err(|error| format!("Could not open linked document: {error}"))?;
        if matches!(loaded, Loaded::External) {
            return Err("Linked file has no Files preview".into());
        }
        self.clear();
        self.gallery = None;
        self.source_guard = guard;
        Ok(Some(target))
    }

    pub(super) fn tick(&mut self, ctx: &Context) {
        self.poll(ctx);
        self.open_requested_companion_link();
        match self.session.as_mut() {
            Some(ViewerSession::Shared(state)) => state.tick(ctx),
            Some(ViewerSession::Archive(state)) => state.tick(ctx),
            Some(ViewerSession::System(state)) => state.poll(ctx),
            Some(ViewerSession::Font(state)) => state.poll(ctx),
            Some(ViewerSession::Notebook(state)) => state.poll(ctx),
            Some(ViewerSession::Book(state)) => state.poll(ctx),
            Some(ViewerSession::Database(state)) => state.poll(ctx),
            Some(ViewerSession::Geography(state)) => state.poll_background(ctx),
            Some(ViewerSession::VcvPatch(state)) => state.poll_panel_job(ctx),
            Some(ViewerSession::Multisample(state)) => state.tick(ctx),
            Some(ViewerSession::Video(state)) => state.tick(ctx),
            Some(ViewerSession::Signals(state)) => state.tick_session(ctx),
            Some(
                ViewerSession::Mail(_)
                | ViewerSession::Calendar(_)
                | ViewerSession::Reference(_)
                | ViewerSession::Canvas(_)
                | ViewerSession::Base(_)
                | ViewerSession::Cartridge(_)
                | ViewerSession::CharacterCard(_)
                | ViewerSession::Minecraft(_)
                | ViewerSession::Toolpath(_)
                | ViewerSession::Brushes(_)
                | ViewerSession::Embroidery(_)
                | ViewerSession::Touchstone(_)
                | ViewerSession::EngineeringComparison(_)
                | ViewerSession::RfComparison(_)
                | ViewerSession::PacketCapture(_)
                | ViewerSession::CanCapture(_)
                | ViewerSession::Optical(_)
                | ViewerSession::PulseSignals(_)
                | ViewerSession::Tags(_)
                | ViewerSession::RadioProgramming(_)
                | ViewerSession::Flowgraph(_)
                | ViewerSession::IqCapture(_)
                | ViewerSession::Eda(_),
            )
            | None => {}
        }
        self.sync_session_path();
        if let Some(ViewerSession::System(state)) = &mut self.session
            && let Some(target) = state.take_browser_target()
        {
            self.system_navigation = Some(target);
            self.request_close();
        }
        self.tick_gallery(ctx);
        self.poll_file_source(ctx);
        self.tick_rename(ctx);
        self.poll_audio_return();
        self.poll_signal_return();
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        copies: &mut super::preview_copy::Copies,
    ) -> bool {
        let mut close = std::mem::take(&mut self.close_requested);
        // A popup owns Escape before either the studio or the host can close.
        if egui::Popup::is_any_open(ui.ctx())
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            egui::Popup::close_all(ui.ctx());
        }
        self.gallery_controls(ui, palette);
        let blocked = self.collection_pending()
            || self.collection_modal()
            || self.rename.open
            || self.rename.busy();
        let editor_enabled = !self.handle_pending_link_input(ui)
            && !self.confirm_close
            && !self.audio_return_saving
            && !self.signal_return_saving
            && !blocked;
        let ctx = ui.ctx().clone();
        let loading_visible = clip_ui::ui_ext::debounced_busy(
            &ctx,
            egui::Id::unique("fm_viewer_opening"),
            self.loading.is_some(),
            clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        if self.session.is_some() {
            let viewport = ui.available_rect_before_wrap();
            ui.add_enabled_ui(editor_enabled, |ui| {
                self.render_file_session(ui, palette, &mut close, copies)
            });
            self.viewer_status_overlay(&ctx, viewport, loading_visible, palette);
        } else {
            let size = ui.available_size().max(egui::vec2(1.0, 120.0));
            ui.allocate_ui_with_layout(
                size,
                egui::Layout::centered_and_justified(egui::Direction::TopDown),
                |ui| {
                    if let Some(error) = &self.error {
                        clip_ui::ui_ext::empty_state(
                            ui,
                            crate::icons::Icon::Alert,
                            "Could not open file",
                            Some(error),
                            palette,
                        );
                    } else if loading_visible {
                        ui.vertical_centered(|ui| {
                            ui.add(egui::Spinner::new().size(20.0));
                            ui.add_space(clip_ui::ui_ext::SPACE_XS);
                            ui.label("Opening file…");
                        });
                    }
                },
            );
        }
        // Dialogs paint after the disabled editor, whose focus registrations must not steal typing.
        self.rename_ui(ui, palette);
        // Studios consume Escape when cancelling their own nested interaction.
        // Any remaining Escape uses the same guarded close as Back to folder,
        // including read-only viewers, loading/error screens and text edit mode.
        if editor_enabled {
            close |=
                ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        }
        if close {
            self.request_close();
        }
        if self.confirm_close
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.confirm_close = false;
        }
        self.close_confirmation(ui, palette);
        if !self.confirm_close {
            self.pending_navigation_target = None;
        }
        !self.active()
    }
    fn viewer_status_overlay(
        &mut self,
        ctx: &egui::Context,
        viewport: egui::Rect,
        loading_visible: bool,
        palette: &AppPalette,
    ) {
        if !loading_visible && self.error.is_none() {
            return;
        }
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
        let shadow = ctx
            .style_of(if palette.is_dark {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            })
            .visuals
            .popup_shadow;
        let max_width = (viewport.width() - 24.).clamp(1., 440.);
        let mut clear_error = false;
        egui::Area::new(egui::Id::unique("fm_viewer_status_overlay"))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .anchor(
                egui::Align2::RIGHT_CENTER,
                viewport.right_center() - ctx.content_rect().right_center() - egui::vec2(12., 0.),
            )
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(colors.panel)
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        if self.error.is_some() {
                            colors.danger
                        } else {
                            colors.border_subtle
                        },
                    ))
                    .corner_radius(egui::CornerRadius::from(
                        clip_ui::ui_ext::CONTROL_CORNER_RADIUS,
                    ))
                    .shadow(shadow)
                    .inner_margin(egui::Margin::from(egui::vec2(
                        clip_ui::ui_ext::BUTTON_PADDING_X,
                        clip_ui::ui_ext::SPACE_XS,
                    )))
                    .show(ui, |ui| {
                        ui.set_max_width(max_width);
                        if loading_visible {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Spinner::new().size(clip_ui::ui_ext::CONTROL_ICON_SIZE),
                                );
                                ui.label("Opening file…");
                            });
                        }
                        if let Some(error) = &self.error {
                            ui.horizontal(|ui| {
                                crate::icons::Icon::Alert.ui(
                                    ui,
                                    clip_ui::ui_ext::CONTROL_ICON_SIZE,
                                    colors.danger,
                                );
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(error).color(colors.danger),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(error);
                                if ui
                                    .add(
                                        clip_ui::ui_ext::icon_button(
                                            crate::icons::Icon::Close,
                                            clip_ui::ui_ext::CONTROL_ICON_SIZE,
                                            colors.raised,
                                            Some(colors.text_secondary),
                                            palette,
                                        )
                                        .compact(),
                                    )
                                    .on_hover_text("Dismiss error")
                                    .clicked()
                                {
                                    clear_error = true;
                                }
                            });
                        }
                    });
            });
        if clear_error {
            self.error = None;
        }
    }

    fn handle_pending_link_input(&mut self, ui: &egui::Ui) -> bool {
        if self.linked_document.is_none() {
            return false;
        }
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.loading = None;
            self.linked_document = None;
        }
        true
    }

    fn poll_audio_return(&mut self) {
        if self.audio_return_saving
            && let Some(ViewerSession::Shared(Studio::Audio(state))) = &mut self.session
        {
            if let Some(path) = state.take_saved_files().into_iter().next() {
                self.audio_result = Some(path);
                self.clear();
            } else if !state.file_write_pending() {
                self.audio_return_saving = false;
                self.confirm_close = true;
            }
        }
    }

    fn poll_signal_return(&mut self) {
        if self.signal_return_saving
            && let Some(ViewerSession::Signals(state)) = &self.session
            && !state.session_write_pending()
        {
            self.signal_return_saving = false;
            if state.save_error().is_some() || state.session_dirty() {
                self.confirm_close = true;
            } else {
                self.clear();
                self.gallery = None;
            }
        }
    }

    fn close_confirmation(&mut self, ui: &mut Ui, palette: &AppPalette) {
        if self.confirm_close {
            egui::Window::new("Unsaved edits")
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .frame(clip_ui::ui_ext::modal_window_frame(ui.ctx(), palette))
                .show(ui.ctx(), |ui| {
                    if clip_ui::ui_ext::modal_header(
                        ui,
                        Some(crate::icons::Icon::Alert),
                        "Unsaved edits",
                        palette,
                    ) {
                        self.confirm_close = false;
                    }
                    if let Some((target, _)) = &self.pending_navigation_target {
                        ui.label(format!("Discard unsaved changes and open {}?", target.path.display()));
                    } else {
                        ui.label(if self.pad_audio {
                            "Save an edited copy beside the original and replace this drum pad layer?"
                        } else {
                            "Save your changes before returning to the folder."
                        });
                    }
                    if let Some(ViewerSession::Signals(state)) = &mut self.session
                        && state.session_path().is_some()
                    {
                        if let Some(error) = state.save_error() {
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                        ui.add_space(clip_ui::ui_ext::SPACE_XS);
                        if ui
                            .add_enabled(
                                state.can_save_open_recipe(),
                                clip_ui::buttons::ButtonRole::Primary
                                    .button("Save and return", palette),
                            )
                            .on_disabled_hover_text("Apply or cancel the equation draft first")
                            .clicked()
                            && state.save_open_recipe(ui.ctx())
                        {
                            self.signal_return_saving = true;
                            self.confirm_close = false;
                        }
                    }
                    if self.pad_audio {
                        ui.add_space(clip_ui::ui_ext::SPACE_XS);
                        if ui
                            .add(
                                clip_ui::buttons::ButtonRole::Primary
                                    .button("Save copy and replace pad", palette),
                            )
                            .clicked()
                            && let Some(ViewerSession::Shared(Studio::Audio(state))) =
                                &mut self.session
                        {
                            match state.save_edited_sibling(ui.input(|input| input.time)) {
                                Ok(()) => {
                                    self.audio_return_saving = true;
                                    self.confirm_close = false;
                                }
                                Err(error) => {
                                    self.error = Some(error);
                                }
                            }
                        }
                    }
                    ui.add_space(clip_ui::ui_ext::SPACE_SM);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                clip_ui::buttons::ButtonRole::Secondary
                                    .button("Keep editing", palette),
                            )
                            .clicked()
                        {
                            self.confirm_close = false;
                        }
                        if ui
                            .add(clip_ui::buttons::ButtonRole::Destructive.button(
                                if self.pad_audio {
                                    "Return without replacing"
                                } else {
                                    "Discard edits"
                                },
                                palette,
                            ))
                            .clicked()
                        {
                            if let Some((target, guard)) = self.pending_navigation_target.take() {
                                self.open_linked_document(target, guard);
                            } else {
                                self.clear();
                                self.gallery = None;
                            }
                        }
                    });
                });
        }
    }

    fn render_session(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        close: &mut bool,
        copies: &mut super::preview_copy::Copies,
    ) {
        let Some(viewer) = &mut self.session else {
            return;
        };
        if let Some(view) = &mut self.inspection {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.show_source, false, "Overview");
                ui.selectable_value(&mut self.show_source, true, "Source");
                ui.weak("Overview shows the file as opened.");
            });
            if !self.show_source {
                view.ui(ui, close, palette);
                return;
            }
        }
        if let Some(workflow) = &mut self.workflow
            && workflow.show(ui, palette, close)
        {
            return;
        }
        let mut target = self
            .link_back
            .as_ref()
            .filter(|_| clip_studios::text_preview::MarkdownNavigation::back_activated(ui, palette))
            .cloned();
        render(viewer, ui, palette, close, copies);
        if let ViewerSession::Shared(Studio::Text(state)) = viewer {
            target = state.take_pending_navigation();
        }
        if !*close
            && ui.is_enabled()
            && let Some(target) = target
        {
            self.navigate_to_document(target);
        }
    }

    fn sync_session_path(&mut self) {
        if let Some(viewer) = &self.session {
            match viewer {
                ViewerSession::System(state) => self.path = Some(state.document.path.clone()),
                ViewerSession::Shared(Studio::Image(state)) => self.path.clone_from(&state.path),
                ViewerSession::Shared(Studio::Text(state)) => {
                    self.path = Some(state.path().to_path_buf())
                }
                ViewerSession::Shared(Studio::Pdf(state)) if !self.office_preview => {
                    self.path = Some(state.path.clone())
                }
                ViewerSession::Shared(Studio::Audio(state)) => self.path = Some(state.path.clone()),
                ViewerSession::Shared(Studio::Sheet(state)) => self.path = state.path.clone(),
                ViewerSession::Shared(Studio::Midi(state)) => self.path.clone_from(&state.path),
                ViewerSession::Shared(Studio::Model(state)) => self.path.clone_from(&state.path),
                ViewerSession::Signals(state) if state.session_path().is_some() => {
                    self.path = state.session_path().map(Path::to_path_buf);
                }
                _ => {}
            }
        }
    }

    pub fn take_system_navigation(&mut self) -> Option<super::system::BrowserTarget> {
        self.system_navigation.take()
    }
    fn navigate_to_document(&mut self, target: clip_studios::text_preview::MarkdownNavigation) {
        if self.archive_location.is_some() || self.archive_export_directory.is_some() {
            self.error = Some("Close the archive viewer before opening linked files.".into());
            return;
        }
        let source_guard = if self.source_guard.is_some() || self.markdown_asset_context.active() {
            let Some(guard) = self.markdown_asset_context.document_guard(&target.path) else {
                self.error = Some("Linked document is outside published search results.".into());
                return;
            };
            Some(guard)
        } else {
            None
        };
        if self.rename.busy() || self.collection_pending() || self.writes_pending() {
            self.error = Some("Wait for file save, export or copy to finish.".into());
            return;
        }
        if self.session_dirty() || self.collection_dirty() {
            self.pending_navigation_target = Some((target, source_guard));
            self.confirm_close = true;
            return;
        }
        self.open_linked_document(target, source_guard);
    }

    fn open_linked_document(
        &mut self,
        target: clip_studios::text_preview::MarkdownNavigation,
        guard: Option<super::search::SourceGuard>,
    ) {
        self.error = None;
        let path = target.path.clone();
        let config = self.config.clone();
        let worker_guard = guard.clone();
        self.linked_document = Some((target, guard));
        self.confirm_close = false;
        self.start_job(path, false, false, move |source, cancel| {
            super::search::SourceGuard::read_checked(worker_guard.as_ref(), cancel, || {
                let scope = if worker_guard.is_some() {
                    little_clip_core::eda::CompanionScope::SourceOnly
                } else {
                    little_clip_core::eda::CompanionScope::Local
                };
                load_file_session(source, &config, None, scope, cancel)
            })
        });
    }

    pub fn request_close(&mut self) -> bool {
        if self.rename.open {
            self.rename.open = false;
            return false;
        }
        if let Some(ViewerSession::VcvPatch(state)) = &self.session
            && state.panel_job_pending()
        {
            state.cancel_panel_job();
            return false;
        }
        if self.rename.busy() || self.collection_pending() || self.writes_pending() {
            self.error = Some("Wait for file save, export or copy to finish.".into());
            return false;
        }
        if self.session_dirty() || self.collection_dirty() {
            self.pending_navigation_target = None;
            self.confirm_close = true;
            return false;
        }
        self.clear();
        self.gallery = None;
        true
    }
    fn clear(&mut self) {
        if let Some(ViewerSession::Shared(state)) = &mut self.session {
            state.stop_playback();
        }
        self.session = None;
        self.workflow = None;
        self.inspection = None;
        self.source = None;
        self.source_path = None;
        self.source_request = None;
        self.office_preview = false;
        self.source_guard = None;
        self.archive_location = None;
        self.archive_export_directory = None;
        self.loading = None;
        self.path = None;
        self.error = None;
        self.confirm_close = false;
        self.pad_audio = false;
        self.pad_trim = None;
        self.audio_return_saving = false;
        self.signal_return_saving = false;
        self.video_start_seconds = 0.0;
        self.linked_document = None;
        self.link_back = None;
        self.pending_navigation_target = None;
    }
    fn open_external(&mut self) {
        if let Some(ViewerSession::Video(state)) = &mut self.session {
            state.stop();
        }
        let saved = match &self.session {
            Some(ViewerSession::Shared(Studio::Text(state))) => state.file_source(),
            Some(ViewerSession::Shared(Studio::Image(state))) => state.file_source(),
            _ => None,
        };
        let path = saved
            .as_ref()
            .map(|source| source.path().to_path_buf())
            .or_else(|| self.path.clone());
        if let Some(path) = path {
            self.external_request = Some(super::external::Request {
                path,
                search: self.source_guard.clone(),
                saved,
            });
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Optical(clip_optics::archive::Media),
    Archive,
    Document(Format),
    Image { max_bytes: usize },
    Audio,
    Timeline,
    Pdf,
    OfficeDoc,
    Midi,
    Scene,
    Model,
    Text,
    Video,
    Binary,
    External,
}
fn image_kind(path: &Path) -> Option<Kind> {
    let max_bytes = if little_clip_core::raw_image::is_raw_image_path(path) {
        little_clip_core::raw_image::DEVELOP_MAX_BYTES
    } else if little_clip_core::item::is_image_path(path) {
        64 * 1024 * 1024
    } else {
        return None;
    };
    Some(Kind::Image { max_bytes })
}

fn kind(path: &Path) -> Kind {
    if clip_studios::arrangement::project_path(path) {
        Kind::Timeline
    } else if let Some(media) = super::optical_view::media(path) {
        Kind::Optical(media)
    } else if super::container_preview::inventory::archive(path) {
        Kind::Archive
    } else if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("dsl"))
        || little_clip_core::diagram::Format::from_path(path).is_some()
        || super::text_strip::is_typescript_source(path)
        || little_clip_core::subtitles::is_subtitle_path(path)
    {
        Kind::Text
    } else if little_clip_core::file_format::is_dicom(path) {
        Kind::Document(Format::Reference)
    } else if let Some(format) = Format::for_path(path) {
        Kind::Document(format)
    } else {
        media_or_fallback(path)
    }
}

// Resolve media and container signatures before falling back to the generic
// text and byte viewers. Ambiguous captures are handled by checked_file_kind.
fn media_or_fallback(path: &Path) -> Kind {
    if super::midi_strip::is_midi(path) {
        Kind::Midi
    } else if let Some(image) = image_kind(path) {
        image
    } else if little_clip_core::audio::is_audio_path(path) {
        Kind::Audio
    } else if little_clip_core::is_video_path(path) {
        Kind::Video
    } else if little_clip_core::pdf::is_pdf_path(path) {
        Kind::Pdf
    } else if little_clip_core::document::is_office_document(path) {
        Kind::OfficeDoc
    } else if little_clip_scene::is_splat_file(path) {
        Kind::Scene
    } else if little_clip_core::presentation::model3d::is_3d_model_file(path) {
        Kind::Model
    } else if little_clip_core::model3d::materials::is_material_file(path)
        || little_clip_ops::is_text_file(path)
    {
        Kind::Text
    } else if super::binary_strip::known(path) {
        Kind::Binary
    } else {
        Kind::External
    }
}

fn checked_file_kind(
    path: &Path,
    length: u64,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<Kind, String> {
    if little_clip_core::audio::is_ambiguous_audio_path(path)
        && little_clip_core::audio::is_audio_file(path, cancelled)
    {
        return Ok(Kind::Audio);
    }
    let format = little_clip_core::file_format::recognize_engineering(path, cancelled)
        .or_else(|| little_clip_core::eda::is_import_path(path, cancelled).then_some(Format::Eda));
    // A cancelled probe also returns None. Do not open a fallback decoder in that case.
    if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("Viewer opening cancelled".into());
    }
    let kind = if format.is_none()
        && path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("cap"))
        && !little_clip_core::raw_image::phase_one_capture(path, cancelled)
    {
        Kind::External
    } else if little_clip_core::model3d::recognize_colmap(path)
        || little_clip_core::model3d::recognize_nx(path)
    {
        Kind::Model
    } else {
        format.map_or_else(|| kind(path), Kind::Document)
    };
    let limit = match kind {
        Kind::Image { max_bytes } => max_bytes as u64,
        Kind::Midi | Kind::Document(Format::Spreadsheet | Format::Notebook) => 32 * 1024 * 1024,
        _ => u64::MAX,
    };
    if length > limit {
        return Err(format!(
            "File exceeds the {} MiB opening limit; use Open externally.",
            limit / (1024 * 1024)
        ));
    }
    Ok(kind)
}

fn load_pinned_map(
    name: &Path,
    mut file: std::fs::File,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<(Loaded, Option<FileSource>), String> {
    use little_clip_core::{
        geography::{Document, trajectory::Trajectory},
        minecraft,
    };

    if file.metadata().map_err(|error| error.to_string())?.is_dir() || minecraft::is_map_file(name)
    {
        let viewer = super::minecraft::Viewer::load_pinned(name, file, cancelled)?;
        return Ok((Loaded::Minecraft(Box::new(viewer)), None));
    }
    let identity = FileSource::capture_file(&file)?;
    let viewer = if Format::for_path(name) == Some(Format::Geography) {
        let document = Document::from_desktop_handoff(name, &mut file, cancelled)?;
        super::geography::Viewer::from_named_document(name, document)
    } else {
        let trajectory = Trajectory::read_open_file(name, &mut file, cancelled)?
            .ok_or("Unsupported map or trajectory file")?;
        super::geography::Viewer::from_trajectory(trajectory)?
    };
    if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("Map opening cancelled".into());
    }
    if FileSource::capture_file(&file)? != identity {
        return Err("Map source changed during opening".into());
    }
    Ok((Loaded::Geography(Box::new(viewer)), Some(identity)))
}

// Separate ordinary-file identity admission/publication from job orchestration.
fn load_file_session(
    source: &Path,
    config: &AppConfig,
    position: Option<super::DocumentPosition>,
    scope: little_clip_core::eda::CompanionScope,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<(Loaded, Option<FileSource>), String> {
    use super::DocumentPosition::{self, IqSamples, RawIq, VideoAudioRange, VideoAudioTrack};
    let revision = position.and_then(DocumentPosition::source_revision);
    let pair_revision = match position {
        Some(IqSamples { pair_revision, .. }) => pair_revision,
        _ => None,
    };
    check_navigation_revision(source, revision, pair_revision, cancelled)?;
    let identity = FileSource::capture(source);
    let loaded = match position {
        Some(VideoAudioTrack) => {
            Loaded::VideoAudio(video_audio::Prepared::load(source, None, cancelled)?)
        }
        Some(VideoAudioRange {
            start_ms, end_ms, ..
        }) => Loaded::VideoAudio(video_audio::Prepared::load(
            source,
            Some((start_ms, end_ms)),
            cancelled,
        )?),
        Some(RawIq { .. }) => super::iq_view::Viewer::load_raw(source, cancelled)
            .map(Box::new)
            .map(Loaded::IqCapture)?,
        _ => load_scoped(source, config, scope, cancelled)?,
    };
    let identity = if matches!(&loaded, Loaded::System(_) | Loaded::Minecraft(_)) {
        None
    } else {
        let identity = identity?;
        if let Loaded::Archive(state) = &loaded
            && state.file_source() != identity
        {
            return Err("Archive changed during opening".into());
        }
        identity.check()?;
        check_navigation_revision(source, revision, pair_revision, cancelled)?;
        Some(identity)
    };
    Ok((loaded, identity))
}

fn check_navigation_revision(
    source: &Path,
    revision: Option<u64>,
    pair_revision: Option<u64>,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<(), String> {
    if let Some(revision) = revision {
        super::filesystem::check_revision(source, revision)?;
    }
    if let Some(expected) = pair_revision
        && little_clip_core::engineering::iq::pair_revision(source, cancelled)? != expected
    {
        return Err("SigMF pair changed after the preview was prepared".into());
    }
    Ok(())
}

#[cfg(test)]
fn load(
    path: &Path,
    config: &AppConfig,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<Loaded, String> {
    load_scoped(
        path,
        config,
        little_clip_core::eda::CompanionScope::Local,
        cancelled,
    )
}

fn load_image(
    path: &Path,
    max_bytes: usize,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<Loaded, String> {
    let source = FileSource::capture(path)?;
    let decoded = DecodedImageData::from_path_cancellable(path, max_bytes, cancelled)?;
    if FileSource::capture(path)? != source {
        return Err("Source changed while opening; open it again.".into());
    }
    let mut graph = None;
    let card =
        super::character_card::Prepared::detect(&decoded, cancelled, &mut graph).map(Box::new);
    Ok(Loaded::Image(decoded, source, card, graph))
}

fn load_scoped(
    path: &Path,
    config: &AppConfig,
    scope: little_clip_core::eda::CompanionScope,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<Loaded, String> {
    if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("Viewer opening cancelled".into());
    }
    if little_clip_core::kernel_interface::classify(path)
        .map_err(|e| e.to_string())?
        .semantic()
    {
        return super::system::collect(path, cancelled)
            .map(|document| Loaded::System(Box::new(document)));
    }
    little_clip_core::kernel_interface::require_content(path).map_err(|e| e.to_string())?;
    let metadata = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if little_clip_core::minecraft::is_map_file(path)
        || (metadata.is_dir() && little_clip_core::minecraft::is_world_directory(path))
    {
        return super::minecraft::Viewer::load(path, cancelled)
            .map(Box::new)
            .map(Loaded::Minecraft);
    }
    if !metadata.is_file() {
        return Err("Only regular files can be inspected".into());
    }
    if let Some(preview) = identify_special_file(path, scope, config, cancelled)? {
        return Ok(preview);
    }
    match checked_file_kind(path, metadata.len(), cancelled)? {
        Kind::Optical(media) => super::optical_view::Viewer::load(path, media, cancelled)
            .map(Box::new)
            .map(Loaded::Optical),
        Kind::Archive => super::container_preview::archive::Viewer::load(path, cancelled)
            .map(Box::new)
            .map(Loaded::Archive),
        Kind::Document(Format::Multisample) => super::multisample::Viewer::load(path, cancelled)
            .map(|viewer| Loaded::Multisample(Box::new(viewer))),
        Kind::Document(Format::Embroidery) => super::embroidery::Viewer::load(path, cancelled)
            .map(Box::new)
            .map(Loaded::Embroidery),
        Kind::Document(
            format @ (Format::Oscilloscope | Format::PowerRecording | Format::LogicCapture),
        ) => super::signal_view::Viewer::load(path, format, cancelled)
            .map(Box::new)
            .map(Loaded::Signals),
        Kind::Document(Format::AnalysisSession) => {
            super::signal_view::Viewer::load_session(path, cancelled)
                .map(Box::new)
                .map(Loaded::Signals)
        }
        Kind::Document(Format::Touchstone) => super::touchstone_view::Viewer::load(path, cancelled)
            .map(Box::new)
            .map(Loaded::Touchstone),
        Kind::Document(Format::PacketCapture) => super::packets_view::Viewer::load(path, cancelled)
            .map(Box::new)
            .map(Loaded::PacketCapture),
        Kind::Document(Format::CanCapture) => super::can_view::Viewer::load(path, cancelled)
            .map(Box::new)
            .map(Loaded::CanCapture),
        Kind::Document(Format::PulseSignals) => super::pulse_view::Viewer::load(path, cancelled)
            .map(Box::new)
            .map(Loaded::PulseSignals),
        Kind::Document(Format::TagCapture | Format::OneWire) => {
            super::tags_view::Viewer::load(path, cancelled)
                .map(Box::new)
                .map(Loaded::Tags)
        }
        Kind::Document(Format::RadioProgramming) => {
            super::radio_view::Viewer::load(path, cancelled)
                .map(Box::new)
                .map(Loaded::RadioProgramming)
        }
        Kind::Document(Format::Flowgraph) => super::flowgraph_view::Viewer::load(path, cancelled)
            .map(Box::new)
            .map(Loaded::Flowgraph),
        Kind::Document(Format::IqCapture) => super::iq_view::Viewer::load(path, cancelled)
            .map(Box::new)
            .map(Loaded::IqCapture),
        Kind::Document(Format::Eda) => super::eda::Viewer::load_scoped(path, scope, cancelled)
            .map(Box::new)
            .map(Loaded::Eda),
        Kind::Document(Format::Toolpath) => {
            super::gcode::Viewer::load(path, cancelled).map(Loaded::Toolpath)
        }
        Kind::Document(Format::VcvPatch) => super::vcv_strip::Viewer::load(path, cancelled)
            .map(|viewer| Loaded::VcvPatch(Box::new(viewer))),
        Kind::Document(Format::Geography) => super::geography::Viewer::load(path, cancelled)
            .map(Box::new)
            .map(Loaded::Geography),
        Kind::Document(Format::Database) => {
            super::database::Viewer::load(path, cancelled).map(Loaded::Database)
        }
        Kind::Document(Format::Calendar) => {
            super::calendar::Viewer::load(path, cancelled).map(Loaded::Calendar)
        }
        Kind::Document(Format::Reference) => load_reference(path, scope, cancelled),
        Kind::Document(Format::JsonCanvas) => super::canvas::Viewer::load(path, cancelled, scope)
            .map(Box::new)
            .map(Loaded::Canvas),
        Kind::Document(Format::ObsidianBase) => super::bases::Viewer::load(path, cancelled, scope)
            .map(Box::new)
            .map(Loaded::Base),
        Kind::Document(Format::Cartridge) => super::cartridge::Viewer::load(path, cancelled, scope)
            .map(Box::new)
            .map(Loaded::Cartridge),
        Kind::Document(Format::Mail) => {
            super::mail::Viewer::load(path, cancelled).map(Loaded::Mail)
        }
        Kind::Document(Format::Book) => {
            super::ebook::Viewer::load(path, cancelled).map(Loaded::Book)
        }
        Kind::Document(Format::Notebook) => {
            super::notebook::viewer::Viewer::load(path, cancelled).map(Loaded::Notebook)
        }
        Kind::Document(Format::Font) => {
            super::font_strip::viewer::Viewer::load(path, cancelled).map(Loaded::Font)
        }
        Kind::Image { max_bytes } => load_image(path, max_bytes, cancelled),
        Kind::Timeline => {
            if scope == little_clip_core::eda::CompanionScope::SourceOnly
                && path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("aup"))
            {
                return Err("Extract the legacy project and its data directory before opening the timeline.".into());
            }
            clip_studios::arrangement::open(path, &Default::default(), cancelled)
                .map(Box::new)
                .map(Loaded::Timeline)
        }
        Kind::Audio => {
            let source = FileSource::capture(path)?;
            let metadata =
                little_clip_core::audio::read_audio_metadata_cancellable(path, cancelled);
            source.check()?;
            Ok(Loaded::Audio(metadata, source))
        }
        Kind::Document(Format::Spreadsheet) => {
            little_clip_core::presentation::spreadsheet::load_spreadsheet(path).map(Loaded::Sheet)
        }
        Kind::Midi => {
            little_clip_core::presentation::midi::MidiData::parse_file(path).map(Loaded::Midi)
        }
        Kind::OfficeDoc => match little_clip_core::document::prepare_office_preview(path)? {
            little_clip_core::document::PreparedOfficePreview::Pdf {
                pdf_path,
                workspace,
            } => Ok(Loaded::OfficePdf {
                pdf_path,
                workspace,
                original_path: path.to_path_buf(),
            }),
            little_clip_core::document::PreparedOfficePreview::Markdown(md) => {
                let text_session = super::text_editor::TextSession::from_markdown(path, md, config);
                Ok(Loaded::Text(Box::new(text_session), None))
            }
        },
        Kind::Text | Kind::Document(Format::Subtitle) => {
            super::text_editor::TextSession::load(path, config).map(|state| {
                let mut bytes = std::io::Cursor::new(state.preview.content.as_bytes());
                let graph = Graph::read_json(path, &mut bytes, metadata.len(), cancelled);
                Loaded::Text(Box::new(state), graph)
            })
        }
        Kind::Video => load_video(path, cancelled),
        Kind::Binary => super::binary_strip::inspection(path, cancelled)
            .map(super::reference::Viewer::from_inspection)
            .map(Box::new)
            .map(Loaded::Reference),
        Kind::External => Ok(Loaded::External),
        Kind::Pdf | Kind::Scene | Kind::Model => FileSource::capture(path).map(|_| Loaded::Path),
    }
}
fn load_reference(
    path: &Path,
    scope: little_clip_core::eda::CompanionScope,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<Loaded, String> {
    // Windows packages open on their manifest or inventory. The archive reader
    // adds a member browser when the source fits its stricter browsing limits.
    if matches!(
        little_clip_core::file_format::inspection_extension(path).as_deref(),
        Some("cab" | "appx" | "msix")
    ) && let Ok(viewer) = super::container_preview::archive::Viewer::load(path, cancelled)
    {
        return Ok(Loaded::Archive(Box::new(viewer)));
    }
    super::reference::Viewer::load(path, cancelled, scope)
        .map(Box::new)
        .map(Loaded::Reference)
}

fn load_video(path: &Path, cancelled: &std::sync::atomic::AtomicBool) -> Result<Loaded, String> {
    video::prepare(path).map(Loaded::Video).or_else(|error| {
        // 5.7K and 8K camera tracks can exceed the playback pixel budget.
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("insv"))
        {
            return Err(error);
        }
        let (mut file, source) =
            crate::file_source::ReadCheck::default().open(path, None, cancelled)?;
        let mut data =
            super::reference::inspect(&mut file, "insv", cancelled, None).map_err(|_| error)?;
        data.detail.push_str(" · Playback unavailable");
        source.check()?;
        Ok(Loaded::Reference(Box::new(
            super::reference::Viewer::from_inspection(data),
        )))
    })
}
// load_file_session checks the same file revision around both reads. Invalid
// tunings and unrelated configurations retain ordinary editor routing.
fn inspect_text(
    path: &Path,
    scope: little_clip_core::eda::CompanionScope,
    config: &AppConfig,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<Option<Loaded>, String> {
    let overview = if little_clip_core::model3d::materials::is_material_file(path) {
        super::material_strip::inspect(path, scope, cancelled)
    } else {
        super::reference::identified(path, cancelled, true).and_then(Result::ok)
    };
    let Some(data) = overview else {
        return Ok(None);
    };
    let view = Box::new(super::reference::Viewer::from_inspection(data));
    if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("Viewer opening cancelled".into());
    }
    Ok(Some(
        match super::text_editor::TextSession::load(path, config) {
            Ok(text) => Loaded::InspectedText(Box::new(text), Some(view)),
            Err(_) => Loaded::Reference(view),
        },
    ))
}

fn identify_special_file(
    path: &Path,
    scope: little_clip_core::eda::CompanionScope,
    config: &AppConfig,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<Option<Loaded>, String> {
    if super::reference::probe::source_ext(path).is_some()
        || little_clip_core::model3d::materials::is_material_file(path)
    {
        return inspect_text(path, scope, config, cancelled);
    }
    if let Some(result) = super::reference::identified(path, cancelled, true) {
        return Ok(Some(Loaded::Reference(Box::new(
            super::reference::Viewer::from_inspection(result?),
        ))));
    }
    if let Some(document) = super::multisample::read_if_identified(path, cancelled) {
        return Ok(Some(Loaded::Multisample(Box::new(
            super::multisample::Viewer::from_identified(path, document),
        ))));
    }
    if little_clip_core::notebook::is_candidate_path(path)
        && little_clip_core::notebook::has_header(path, cancelled)?
    {
        little_clip_core::notebook::inspect(path, cancelled)?;
        return Ok(Some(Loaded::Handwritten));
    }
    if let Some(trajectory) =
        little_clip_core::geography::trajectory::Trajectory::read_if_identified(path, cancelled)?
    {
        return super::geography::Viewer::from_trajectory(trajectory)
            .map(|viewer| Some(Loaded::Geography(Box::new(viewer))));
    }
    if super::eda::identified(path, cancelled) {
        return super::eda::Viewer::load_scoped(path, scope, cancelled)
            .map(Box::new)
            .map(Loaded::Eda)
            .map(Some);
    }
    if little_clip_core::brushes::is_brush_file(path) {
        let viewer = super::brush_strip::Viewer::load(path, cancelled)?;
        return Ok(Some(Loaded::Brushes(Box::new(viewer))));
    }
    Ok(None)
}

fn session(
    loaded: Loaded,
    path: PathBuf,
    config: &AppConfig,
    video_start: f64,
    check: crate::file_source::ReadCheck,
) -> ViewerSession {
    match loaded {
        Loaded::Comparison([base, revised]) => {
            ViewerSession::Shared(Studio::Comparison(Box::new(DiffViewerState::new(
                base,
                revised,
                little_clip_ops::diff::DiffDisplayMode::SideBySide,
            ))))
        }
        Loaded::EngineeringComparison(view) => ViewerSession::EngineeringComparison(view),
        Loaded::Archive(mut state) => {
            state.set_check(check);
            ViewerSession::Archive(state)
        }
        Loaded::Handwritten => ViewerSession::Shared(Studio::Pdf(Box::new(
            PdfEditorState::new_notebook_checked(path, check),
        ))),
        Loaded::Notebook(viewer) => ViewerSession::Notebook(viewer),
        Loaded::Book(viewer) => ViewerSession::Book(viewer),
        Loaded::Multisample(mut viewer) => {
            viewer.set_check(check);
            ViewerSession::Multisample(viewer)
        }
        Loaded::Brushes(viewer) => ViewerSession::Brushes(viewer),
        Loaded::Embroidery(viewer) => ViewerSession::Embroidery(viewer),
        Loaded::Signals(mut viewer) => {
            viewer.set_check(check);
            ViewerSession::Signals(viewer)
        }
        Loaded::RfComparison(mut viewer) => {
            viewer.set_check(check);
            ViewerSession::RfComparison(viewer)
        }
        Loaded::Touchstone(mut viewer) => {
            viewer.set_check(check);
            ViewerSession::Touchstone(viewer)
        }
        Loaded::PacketCapture(mut viewer) => {
            viewer.set_check(check);
            ViewerSession::PacketCapture(viewer)
        }
        Loaded::CanCapture(mut viewer) => {
            viewer.set_check(check);
            ViewerSession::CanCapture(viewer)
        }
        Loaded::Optical(viewer) => ViewerSession::Optical(viewer),
        Loaded::PulseSignals(viewer) => ViewerSession::PulseSignals(viewer),
        Loaded::Tags(mut viewer) => {
            viewer.set_check(check);
            ViewerSession::Tags(viewer)
        }
        Loaded::RadioProgramming(viewer) => ViewerSession::RadioProgramming(viewer),
        Loaded::Flowgraph(viewer) => ViewerSession::Flowgraph(viewer),
        Loaded::IqCapture(mut viewer) => {
            viewer.set_check(check);
            ViewerSession::IqCapture(viewer)
        }
        Loaded::Eda(viewer) => ViewerSession::Eda(viewer),
        Loaded::Toolpath(viewer) => ViewerSession::Toolpath(viewer),
        Loaded::VcvPatch(viewer) => ViewerSession::VcvPatch(viewer),
        Loaded::Geography(viewer) => ViewerSession::Geography(viewer),
        Loaded::Minecraft(mut viewer) => {
            viewer.set_check(check);
            ViewerSession::Minecraft(viewer)
        }
        Loaded::Database(viewer) => ViewerSession::Database(viewer),
        Loaded::Calendar(viewer) => ViewerSession::Calendar(viewer),
        Loaded::Reference(viewer) => ViewerSession::Reference(viewer),
        Loaded::Canvas(mut viewer) => {
            viewer.maps.configure(config.geo_assets_dir());
            ViewerSession::Canvas(viewer)
        }
        Loaded::Base(viewer) => ViewerSession::Base(viewer),
        Loaded::Cartridge(viewer) => ViewerSession::Cartridge(viewer),
        Loaded::Mail(viewer) => ViewerSession::Mail(viewer),
        Loaded::Font(viewer) => ViewerSession::Font(viewer),
        Loaded::System(document) => {
            ViewerSession::System(super::system::Inspector::new(*document).into())
        }
        Loaded::Image(data, source, card, _) => {
            let title = super::display_path(&path);
            let image = Box::new(
                ImagePreviewState::from_decoded(data, Some(path), title, config)
                    .with_file_source(source),
            );
            match card {
                Some(card) => ViewerSession::CharacterCard(Box::new(
                    super::character_card::Viewer::new(*card, image),
                )),
                None => ViewerSession::Shared(Studio::Image(image)),
            }
        }
        Loaded::Video(prepared) => ViewerSession::Video(Box::new(video::Video::new(
            path,
            prepared,
            video_start,
            config.file_manager.video_subtitles_enabled,
            check,
        ))),
        Loaded::VideoAudio(prepared) => {
            ViewerSession::Shared(Studio::Audio(Box::new(prepared.studio(config))))
        }
        Loaded::InspectedText(state, _) | Loaded::Text(state, _) => {
            ViewerSession::Shared(Studio::Text(state))
        }
        Loaded::Sheet(data) => {
            ViewerSession::Shared(Studio::Sheet(SpreadsheetViewerState::new(data, Some(path))))
        }
        Loaded::Midi(data) => {
            ViewerSession::Shared(Studio::Midi(MidiViewerState::from_parsed_file(path, data)))
        }
        Loaded::OfficePdf {
            pdf_path,
            workspace,
            original_path,
        } => {
            let title = original_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "document".to_string());
            ViewerSession::Shared(Studio::Pdf(Box::new(
                PdfEditorState::new(pdf_path)
                    .with_title(title)
                    .with_office_workspace(workspace)
                    .with_protected_outputs(),
            )))
        }
        Loaded::Timeline(project) => ViewerSession::Shared(Studio::Timeline(Box::new(
            clip_studios::arrangement::Studio::opened(*project),
        ))),
        Loaded::Audio(metadata, source) => ViewerSession::Shared(Studio::Audio(Box::new(
            AudioPreviewState::new_with_metadata_checked(
                path.clone(),
                super::display_path(&path),
                metadata,
                check,
            )
            .with_editor(config.audio.editor.clone())
            .with_file_source(source),
        ))),
        _ if little_clip_core::pdf::is_pdf_path(&path) => ViewerSession::Shared(Studio::Pdf(
            Box::new(PdfEditorState::new_checked(path, check).with_protected_outputs()),
        )),
        _ if little_clip_scene::is_splat_file(&path) => ViewerSession::Shared(Studio::Scene(
            SplatViewerState::from_file_checked(path, check)
                .with_config(config.model3d.clone())
                .into(),
        )),
        _ => ViewerSession::Shared(Studio::Model(
            Model3dViewerState::from_file_checked(path, check).with_config(config.model3d.clone()),
        )),
    }
}
fn render(
    viewer: &mut ViewerSession,
    ui: &mut Ui,
    palette: &AppPalette,
    close: &mut bool,
    copies: &mut super::preview_copy::Copies,
) {
    match viewer {
        ViewerSession::Archive(state) => state.ui(ui, close, palette),
        ViewerSession::Notebook(state) => state.ui(ui, close, palette),
        ViewerSession::Book(state) => state.ui(ui, close, palette),
        ViewerSession::Multisample(state) => state.ui(ui, close, palette),
        ViewerSession::Brushes(state) => state.ui(ui, close, palette),
        ViewerSession::Embroidery(state) => state.ui(ui, close, palette),
        ViewerSession::Eda(state) => state.ui(ui, close, palette),
        ViewerSession::Toolpath(state) => state.ui(ui, close, palette),
        ViewerSession::VcvPatch(state) => state.ui(ui, close, palette),
        ViewerSession::Geography(state) => state.ui(ui, close, palette),
        ViewerSession::Minecraft(state) => state.ui(ui, palette),
        ViewerSession::Database(state) => state.ui(ui, close, palette),
        ViewerSession::Calendar(state) => state.ui(ui, close, palette),
        ViewerSession::Reference(state) => state.ui(ui, close, palette),
        ViewerSession::Canvas(state) => state.ui(ui, close, palette, copies),
        ViewerSession::Base(state) => state.ui(ui, close, palette),
        ViewerSession::Cartridge(state) => state.ui(ui, close, palette),
        ViewerSession::CharacterCard(state) => {
            if let Some(image) = state.ui(ui, close, palette) {
                *viewer = ViewerSession::Shared(Studio::Image(image));
            }
        }
        ViewerSession::Mail(state) => state.ui(ui, close, palette),
        ViewerSession::Font(state) => state.ui(ui, close, palette),
        ViewerSession::System(state) => state.ui(ui, close, palette),
        ViewerSession::Shared(state) => state.render(ui, palette, close),
        ViewerSession::EngineeringComparison(state) => state.ui(ui, close, palette),
        ViewerSession::Signals(state) => state.ui(ui, close, palette, copies),
        ViewerSession::Touchstone(state) => state.ui(ui, close, palette, copies),
        ViewerSession::RfComparison(state) => state.ui(ui, close, palette),
        ViewerSession::PacketCapture(state) => state.ui(ui, close, palette, copies),
        ViewerSession::CanCapture(state) => state.ui(ui, close, palette, copies),
        ViewerSession::Optical(state) => state.ui(ui, close, palette, copies),
        ViewerSession::PulseSignals(state) => state.ui(ui, close, palette),
        ViewerSession::Tags(state) => state.ui(ui, close, palette, copies),
        ViewerSession::RadioProgramming(state) => state.ui(ui, close, palette),
        ViewerSession::Flowgraph(state) => state.ui(ui, close, palette),
        ViewerSession::IqCapture(state) => state.ui(ui, close, palette, copies),
        ViewerSession::Video(state) => state.ui(ui, close, palette, copies),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn finish_loading(viewers: &mut Viewers, ctx: &Context) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while viewers.loading.is_some() {
            viewers.poll(ctx);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn timeline_projects_reach_the_editor() {
        for ext in ["AUP", "aup3", "aup4", "lscdaw"] {
            assert_eq!(
                kind(&std::path::PathBuf::from("edit").with_extension(ext)),
                Kind::Timeline
            );
        }
    }
    #[test]
    fn blender_projects_open_in_the_model_studio() {
        assert!(matches!(kind(Path::new("kettle.BLEND")), Kind::Model));
    }

    #[test]
    fn volume_inputs_reach_the_interactive_viewer_instead_of_generic_archive_or_binary_views() {
        use clip_file_formats::{inspection::Visual, reference::Content};
        let base =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../clip-file-formats/tests/fixtures");
        let token = false.into();
        let tmp = tempfile::tempdir().unwrap();
        for (source, name) in [
            ("phantom.dcm", "Scan.DCM"),
            ("phantom.nii.gz", "Study.NII.GZ"),
            ("phantom.nrrd", "Study.NRRD"),
        ] {
            let path = tmp.path().join(name);
            std::fs::copy(base.join(source), &path).unwrap();
            assert_eq!(kind(&path), Kind::Document(Format::Reference), "{name}");
            let strip = super::super::reference::load(&path, &token);
            let Some(Content::Inspection(doc)) = strip.reference().map(AsRef::as_ref) else {
                panic!("{name}")
            };
            assert!(strip.image.is_some());
            assert!(matches!(doc.visual, Visual::Volume(None)));
            assert!(
                matches!(
                    load(&path, &AppConfig::default(), &token),
                    Ok(Loaded::Reference(_))
                ),
                "{name}"
            );
        }
    }

    #[test]
    fn audio_headers_route_files_strips_and_studios() {
        let root = tempfile::tempdir().unwrap();
        let config = AppConfig::default();
        let token = false.into();
        for (fixture, name, format) in [
            ("tones.au", "sun.SND", "AU"),
            ("tones.dts", "surround.DTS", "DTS"),
            ("tones.amr", "speech.AMR", "AMR"),
        ] {
            let path = root.path().join(name);
            std::fs::copy(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../little-clip-core/tests/fixtures/audio")
                    .join(fixture),
                &path,
            )
            .unwrap();
            assert!(matches!(
                load(&path, &config, &token).unwrap(),
                Loaded::Audio(Some(meta), _) if meta.format == format
            ));
        }
        let tree = root.path().join("board.dts");
        std::fs::write(&tree, "/dts-v1/;\n/ { model = \"Board\"; };").unwrap();
        assert!(matches!(
            load(&tree, &config, &token).unwrap(),
            Loaded::Reference(_)
        ));
        let sample = root.path().join("akai.snd");
        std::fs::write(&sample, b"\x01\x04SYNTH SAMPLE\0\xff").unwrap();
        assert!(!matches!(
            load(&sample, &config, &token).unwrap(),
            Loaded::Audio(..)
        ));

        let directory = super::super::filesystem::read_directory(root.path(), &token).unwrap();
        let ctx = Context::default();
        let mut previews = super::super::previews::EntryPreviews::default();
        for entry in &directory.entries {
            assert_eq!(
                entry.is_audio(),
                matches!(
                    entry.name.as_str(),
                    "sun.SND" | "surround.DTS" | "speech.AMR"
                ),
                "{}",
                entry.name
            );
            if entry.is_audio() {
                super::super::tests::wait_for_preview(|| {
                    previews.poll(&ctx);
                    previews
                        .listing(entry)
                        .is_some_and(|ready| ready.data.waveform.iter().any(|peak| *peak > 0.05))
                });
            }
        }
    }

    #[test]
    fn inspection_preserves_source_editors_and_ambiguous_program_files() {
        let folder = tempfile::tempdir().unwrap();
        let config = AppConfig::default();
        let token = false.into();
        let open = |file: &str, bytes: &[u8]| {
            let path = folder.path().join(file);
            std::fs::write(&path, bytes).unwrap();
            load(&path, &config, &token).unwrap()
        };
        for (name, text) in [
            (
                "launch.desktop",
                "[Desktop Entry]\nType=Application\nName=Example\nExec=example %F\n",
            ),
            ("a.service", "[Service]\nExecStart=/bin/example\n"),
            ("library.mtl", "newmtl Jade\nKd 0.1 0.8 0.6\n"),
            ("a.rules", "SUBSYSTEM==\"usb\", GROUP=\"example\"\n"),
            ("a.scala", "Tuning\n2\n3/2\n2/1\n"),
            ("a.scl", "Tuning\n2\n500.0\n1200.0\n"),
        ] {
            assert!(
                matches!(
                    open(name, text.as_bytes()),
                    Loaded::InspectedText(_, Some(_))
                ),
                "{name}"
            );
        }
        assert!(matches!(
            open("empty.mtl", b"# Material notes\n"),
            Loaded::Text(..)
        ));
        assert!(matches!(
            open("Main.scala", b"object Main extends App { println(42) }"),
            Loaded::Text(..)
        ));
        assert!(matches!(
            open("image.pgm", b"P5\n1 1\n255\n\xff"),
            Loaded::Image(..)
        ));
        assert!(matches!(
            open("preset.pgm", &[0xc0, 31, 0xc1, 8]),
            Loaded::Reference(_)
        ));
    }

    #[test]
    fn schema_files_open_as_editable_source_and_have_named_strips() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = false.into();
        for (extension, language, body) in [
            ("CAPNP", "Cap'n Proto", "struct Port { name @0 :Text; }"),
            ("proto", "Protobuf", "message Port { string name = 1; }"),
        ] {
            let path = dir.path().join(format!("link.{extension}"));
            std::fs::write(&path, body).unwrap();
            assert!(super::super::text_strip::known_text(&path));
            let strip = super::super::text_strip::load(&path, &cancel).unwrap();
            assert_eq!(strip.language, language);
            let Loaded::Text(session, None) = load(&path, &AppConfig::default(), &cancel).unwrap()
            else {
                panic!("{extension} did not open in the text editor")
            };
            assert_eq!(session.preview.content.as_str(), body);
        }
    }

    #[test]
    fn comfy_json_keeps_source_and_loads_an_inspectable_graph() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workflow.json");
        std::fs::write(
            &path,
            r#"{"nodes":[{"id":1,"type":"Sampler","pos":[10,20]}],"links":[]}"#,
        )
        .unwrap();
        let token = std::sync::atomic::AtomicBool::new(false);
        let Loaded::Text(_, Some(graph)) = load(&path, &AppConfig::default(), &token).unwrap()
        else {
            panic!("Missing workflow")
        };
        assert_eq!(graph.nodes[0].0, "Sampler");
        std::fs::write(&path, r#"{"version":2}"#).unwrap();
        assert!(matches!(
            load(&path, &AppConfig::default(), &token).unwrap(),
            Loaded::Text(_, None)
        ));
    }

    #[test]
    fn optical_field_opens_through_the_guarded_files_session() {
        use clip_optics::{
            archive,
            field::{Field, Grid},
        };
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("beam.lscfield");
        let g = Grid::new(8, 0.025, 550.).unwrap();
        let wave = Field::generate(g, |_, _| 1.0.into());
        std::fs::write(&file, archive::encode_field(&wave, None, "Beam").unwrap()).unwrap();
        let (loaded, source) = load_file_session(
            &file,
            &AppConfig::default(),
            None,
            little_clip_core::eda::CompanionScope::Local,
            &false.into(),
        )
        .unwrap();
        assert!(matches!(loaded, Loaded::Optical(_)));
        assert_eq!(source, Some(FileSource::capture(&file).unwrap()));
    }

    #[test]
    fn files_compare_opens_kicad_sheet_changes() {
        use egui_kittest::kittest::Queryable;
        let folder = tempfile::tempdir().unwrap();
        let paths = ["before.kicad_sch", "after.kicad_sch"].map(|name| folder.path().join(name));
        for (path, end_y) in paths.iter().zip([0, 3]) {
            std::fs::write(path, format!(
                "(kicad_sch (version 20231120) (generator eeschema) (wire (pts (xy 0 0) (xy 10 {end_y}))))"
            )).unwrap();
        }
        let harness = files_comparison(paths, "Changed source objects");
        assert!(harness.query_by_label("Changes only").is_some());
    }

    #[test]
    fn files_compare_opens_fabrication_pairs_including_empty_eagle_paste() {
        use egui_kittest::kittest::Queryable;
        let folder = tempfile::tempdir().unwrap();
        let pairs = [
            (
                ["soldermask_bottom.gbr", "soldermask_top.gbr"],
                ["Soldermask,Bot,1", "Soldermask,Top,1"],
                false,
            ),
            (
                ["solderpaste_bottom.gbr", "solderpaste_top.gbr"],
                ["Paste,Bot", "Paste,Top"],
                true,
            ),
            (
                ["before-copper.gbr", "after-copper.gbr"],
                ["Copper,L2,Bot,Mixed"; 2],
                false,
            ),
        ];
        for (names, roles, empty) in pairs {
            let paths = names.map(|name| folder.path().join(name));
            for (index, (path, role)) in paths.iter().zip(roles).enumerate() {
                let artwork = if empty {
                    String::new()
                } else {
                    format!("%ADD10R,2X2*%\nD10*\nX{}Y0D03*\n", index * 10000)
                };
                std::fs::write(path, format!(
                    "G04 EAGLE Gerber X2 export*\nG04 #@! %TF.Part,Single*\nG04 #@! %TF.FileFunction,{role}*\nG04 #@! %TF.FilePolarity,Positive*\nG04 #@! %TF.GenerationSoftware,Autodesk,EAGLE,9.0.0*\nG04 #@! %TF.CreationDate,2019-08-08T19:20:38Z*\n%MOMM*%\n%FSLAX34Y34*%\n{artwork}M02*\n"
                )).unwrap();
            }
            let label = if empty {
                "Both layers are empty"
            } else {
                "Added 2.0000 mm²"
            };
            let harness = files_comparison(paths, label);
            assert!(harness.query_by_label("Hold B").is_some());
        }
        let paths = ["before.xln", "after.drl"].map(|name| folder.path().join(name));
        for path in &paths {
            std::fs::write(path, "M48\nMETRIC,TZ\nT01C1\n%\nT01\nX1.0Y1.0\nM30\n").unwrap();
        }
        let harness = files_comparison(paths, "Added 0 mm²");
        assert!(harness.query_by_label("Changes only").is_some());
    }

    #[test]
    fn files_compare_opens_kicad_board_tracks() {
        use egui_kittest::kittest::Queryable;
        let folder = tempfile::tempdir().unwrap();
        let paths = ["before.kicad_pcb", "after.kicad_pcb"].map(|name| folder.path().join(name));
        for (path, width) in paths.iter().zip([0.25, 0.30]) {
            std::fs::write(
                path,
                format!(
                    r#"(kicad_pcb (version 20240108)
                (segment (start 0 0) (end 10 0) (width {width}) (layer "F.Cu") (net 0))
                (segment (start 0 5) (end 10 5) (width 0.25) (layer "B.Cu") (net 0)))"#
                ),
            )
            .unwrap();
        }
        let mut harness = files_comparison(paths, "Added 1 objects");
        assert!(harness.query_by_label("Layers · A and B").is_some());
        assert!(harness.query_by_label("B.Cu").is_some());
        harness.get_by_label("F.Cu").click();
        wait_for_files(&mut harness, "Added 0 objects");
        harness.get_by_label("Show all").click();
        wait_for_files(&mut harness, "Added 1 objects");
    }

    #[test]
    fn files_compare_opens_spice_waveforms_and_selects_residual() {
        use egui_kittest::kittest::Queryable;
        let folder = tempfile::tempdir().unwrap();
        let paths = ["before.raw", "after.raw"].map(|name| folder.path().join(name));
        for (path, middle) in paths.iter().zip([1, 2]) {
            std::fs::write(path, format!(
                "Title: Compare\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 3\nVariables:\n0 time time\n1 v(out) voltage\nValues:\n0 0 0\n1 1 {middle}\n2 3 0\n"
            )).unwrap();
        }
        let mut harness = files_comparison(paths, "Overlay");
        assert!(harness.query_by_label("Waveforms").is_some());
        harness.get_by_label("B − A").click();
        harness.run();
        assert!(
            harness
                .query_by_label_contains("linear interpolation in the shared domain")
                .is_some()
        );
    }

    #[test]
    fn files_compare_shows_changed_inner_gerber_job_rules() {
        use egui_kittest::kittest::Queryable;
        let folder = tempfile::tempdir().unwrap();
        let paths = ["before.gbrjob", "after.gbrjob"].map(|name| folder.path().join(name));
        for (path, width) in paths.iter().zip([0.2, 0.3]) {
            std::fs::write(path, format!(
                r#"{{"DesignRules":[{{"Layers":"Outer","MinLineWidth":0.15}},{{"Layers":"Inner","MinLineWidth":{width}}}]}}"#
            )).unwrap();
        }
        let harness = files_comparison(paths, "Rule · Inner · MinLineWidth");
        assert!(
            harness
                .query_by_label("Rule · Outer · MinLineWidth")
                .is_none()
        );
        assert!(harness.query_by_label("0.2").is_some());
        assert!(harness.query_by_label("0.3").is_some());
    }

    #[test]
    fn files_waveform_strip_opens_another_positively_identified_waveform() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let folder = tempfile::tempdir().unwrap();
        let [before, after, camera] =
            ["first.raw", "second.raw", "camera.raw"].map(|name| folder.path().join(name));
        for (path, signal) in [(&before, "v(in)"), (&after, "v(out)")] {
            std::fs::write(path, format!(
                "Title: Strip\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 2\nVariables:\n0 time time\n1 {signal} voltage\nValues:\n0 0 0\n1 1 2\n"
            )).unwrap();
        }
        std::fs::write(&camera, b"II\0\0").unwrap();
        let mut viewers = Viewers::default();
        viewers.open_collection(
            before.clone(),
            vec![before, after.clone(), camera],
            Default::default(),
        );
        let mut harness = files_harness(viewers);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(card) = harness.query_by_label("second.raw")
                && !card.accesskit_node().is_disabled()
            {
                card.click();
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            harness.step();
            std::thread::sleep(Duration::from_millis(5));
        }
        wait_for_files(&mut harness, "v(out) [0.0000..2.0000]");
        assert_eq!(harness.state().path.as_ref(), Some(&after));
        assert!(harness.query_by_label("camera.raw").is_none());
    }

    #[test]
    fn files_compare_opens_ltspice_schematics_with_source_units() {
        use egui_kittest::kittest::Queryable;
        let folder = tempfile::tempdir().unwrap();
        let paths = ["before.asc", "after.asc"].map(|name| folder.path().join(name));
        for (path, angle) in paths.iter().zip(["R90", "M90"]) {
            std::fs::write(path, format!(
                "Version 4\nSHEET 1 880 680\nWIRE 0 0 60 0\nSYMBOL missing 60 0 {angle}\nSYMATTR InstName X1\n"
            )).unwrap();
        }
        let harness = files_comparison(paths, "Changed source objects");
        assert!(harness.query_by_label_contains("sheet units/px").is_some());
        for side in ["A", "B"] {
            assert!(
                harness
                    .query_by_label_contains(&format!("{side}: 1 missing or unreadable local .asy"))
                    .is_some()
            );
        }
        assert!(harness.query_by_label("Edge tolerance").is_none());
    }

    fn files_comparison(
        paths: [PathBuf; 2],
        ready_label: &str,
    ) -> egui_kittest::Harness<'static, Viewers> {
        let mut viewers = Viewers::default();
        viewers.open_comparison(paths, std::collections::HashMap::new());
        let mut harness = files_harness(viewers);
        wait_for_files(&mut harness, ready_label);
        harness
    }

    #[test]
    fn files_plot_settings_open_the_verified_sibling_with_matched_traces() {
        use egui_kittest::kittest::Queryable;
        let folder = tempfile::tempdir().unwrap();
        let plt = folder.path().join("filter.plt");
        let raw = folder.path().join("filter.raw");
        std::fs::write(&plt, "[Transient Analysis]\n{\nNpanes: 1\n{\ntraces: 2 {1,0,\"V(out)\"} {2,0,\"V(missing)\"}\nLog: 0 0 0\n}\n}\n").unwrap();
        std::fs::write(&raw, "Title: Filter\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 3\nNo. Points: 2\nVariables:\n0 time time\n1 v(in) voltage\n2 v(out) voltage\nValues:\n0 0 0 0\n1 1 2 1\n").unwrap();
        let mut viewers = Viewers::default();
        viewers.open(plt);
        let mut harness = files_harness(viewers);
        let link = "Waveform · filter.raw";
        wait_for_files(&mut harness, link);
        harness.get_by_label(link).click();
        wait_for_files(
            &mut harness,
            "Matched 1 of 2 saved traces · View fitted to visible traces",
        );
        assert_eq!(harness.state().path.as_ref(), Some(&raw));
    }

    #[test]
    fn external_library_deck_explains_before_running_and_links_the_card() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("external.cir");
        std::fs::write(
            &path,
            "External circuit\n.lib \"model.lib\" tt\nV1 in 0 1\n.op\n.end\n",
        )
        .unwrap();
        let mut viewers = Viewers::default();
        viewers.open(path);
        let mut harness = files_harness(viewers);
        wait_for_files(&mut harness, "Run Simulation");
        assert!(
            harness
                .get_by_label("Run Simulation")
                .accesskit_node()
                .is_disabled()
        );
        harness
            .get_by_label_contains("Line 2 · External libraries")
            .click();
        harness.run();
        assert!(harness.query_by_label("Simulation results").is_none());
    }

    #[test]
    fn files_opens_generated_schematic_and_prefers_a_saved_drawing() {
        use egui_kittest::kittest::Queryable;
        let folder = tempfile::tempdir().unwrap();
        for saved in [false, true] {
            let deck = folder
                .path()
                .join(if saved { "saved.cir" } else { "generated.cir" });
            std::fs::write(
                &deck,
                "Circuit\nV1 in 0 1\nR1 in out 1k\nC1 out 0 1u\n.op\n.end\n",
            )
            .unwrap();
            if saved {
                std::fs::write(deck.with_extension("asc"), "Version 4\nSHEET 1 400 200\nWIRE 0 0 150 0\nSYMBOL missing 150 0 R0\nSYMATTR InstName R1\n").unwrap();
            }
            let mut viewers = Viewers::default();
            viewers.open(deck);
            let mut harness = files_harness(viewers);
            wait_for_files(&mut harness, "Circuit drawing");
            let label = if saved {
                "Saved drawing"
            } else {
                "Generated from netlist"
            };
            assert!(harness.query_by_label(label).is_some());
            if saved {
                assert!(harness.query_by_label("Missing local symbols").is_some());
            } else {
                harness.get_by_label("R1").click();
                harness.run();
                harness.get_by_label("Source line 3").click();
                harness.run();
                assert!(harness.query_by_label("Find next").is_some());
            }
        }
    }

    #[test]
    fn files_runs_simulation_only_after_explicit_action_and_opens_raw_results() {
        use egui_kittest::kittest::{NodeT, Queryable};
        use little_clip_core::eda::spice::simulation::check_support;

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("trusted_rc.cir");
        std::fs::write(
            &path,
            include_bytes!("../../../little-clip-core/tests/fixtures/eda/trusted_rc.cir"),
        )
        .unwrap();
        let mut viewers = Viewers::default();
        viewers.open(path);
        let mut harness = files_harness(viewers);
        wait_for_files(&mut harness, "Run Simulation");
        assert!(harness.query_by_label("Simulation results").is_none());
        let run = harness.get_by_label("Run Simulation");
        if run.accesskit_node().is_disabled() {
            assert!(check_support(&std::sync::atomic::AtomicBool::new(false)).is_err());
            return;
        }
        run.click();
        if let Err(reason) = check_support(&std::sync::atomic::AtomicBool::new(false)) {
            wait_for_files(&mut harness, &reason);
            assert!(harness.query_by_label("Simulation results").is_none());
            return;
        }
        wait_for_files(&mut harness, "Simulation results");
        assert!(harness.query_by_label("Analysis: Transient").is_some());
        harness.get_by_label("Back to deck").click();
        harness.run();
        assert!(harness.query_by_label("View results").is_some());
    }

    fn files_harness(viewers: Viewers) -> egui_kittest::Harness<'static, Viewers> {
        let palette =
            crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
        let mut copies = super::super::preview_copy::Copies::default();
        egui_kittest::Harness::builder()
            .allow_missing_glyphs()
            .with_size(egui::vec2(880.0, 550.0))
            .build_ui_state(
                move |ui, viewers: &mut Viewers| {
                    viewers.tick(ui.ctx());
                    viewers.ui(ui, &palette, &mut copies);
                },
                viewers,
            )
    }

    #[test]
    fn archive_ltspice_viewer_leaves_adjacent_symbol_definitions_unresolved() {
        use egui_kittest::kittest::Queryable;
        let folder = tempfile::tempdir().unwrap();
        let path = super::super::eda::ltspice_companion_fixture(folder.path());
        let mut viewers = Viewers {
            archive_location: Some((folder.path().into(), folder.path().join("source.zip"))),
            ..Default::default()
        };
        viewers.open(path);
        let mut harness = files_harness(viewers);
        wait_for_files(&mut harness, "Unresolved local symbol definitions");
        assert!(harness.query_by_label("local").is_some());
    }

    fn wait_for_files(harness: &mut egui_kittest::Harness<'_, Viewers>, ready_label: &str) {
        use egui_kittest::kittest::Queryable;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while harness.query_by_label(ready_label).is_none() {
            assert!(
                std::time::Instant::now() < deadline,
                "Files did not render {ready_label}"
            );
            harness.step();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn known_binaries_open_the_byte_inspector_without_execution() {
        let directory = tempfile::tempdir().unwrap();
        let config = AppConfig::default();
        for filename in [
            "object.o",
            "static.a",
            "tool.ELF",
            "module.wasm",
            "tool.exe",
            "library.so",
            "library.so.1.2",
            "library.dll",
            "module.dylib",
            "unknown.bin",
        ] {
            let path = directory.path().join(filename);
            let bytes = b"\0asm\x01\0\0\0\x0a\x01\0";
            std::fs::write(&path, bytes).unwrap();
            assert!(matches!(kind(&path), Kind::Binary), "{filename}");
            assert!(
                matches!(
                    load(&path, &config, &false.into()),
                    Ok(Loaded::Reference(_))
                ),
                "{filename}"
            );
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
        assert!(!super::super::binary_strip::known(Path::new("memo.so.txt")));
    }

    #[test]
    fn native_diagram_extensions_select_guarded_text_studios() {
        for name in [
            "drawing.pikchr",
            "drawing.svgbob",
            "drawing.mermaid",
            "drawing.lini",
            "drawing.gv",
            "drawing.graphviz",
            "drawing.bpmn",
            "drawing.bpmn2",
            "drawing.wavejson",
            "drawing.wavedrom",
            "drawing.nomnoml",
            "drawing.noml",
            "schema.dbml",
            "diagram.goat",
            "packet.bytefield",
            "schema.er",
            "schema.erd",
            "sequence.puml",
            "class.plantuml",
            "diagram.blockdiag",
            "diagram.seqdiag",
            "diagram.actdiag",
            "diagram.nwdiag",
            "diagram.packetdiag",
            "diagram.rackdiag",
            "diagram.ditaa",
            "diagram.tikz",
            "diagram.pgf",
            "diagram.pgfplots",
            "diagram.uxf",
            "diagram.umlet",
            "diagram.symbolator",
            "diagram.symbolator.vhdl",
            "diagram.symbolator.v",
            "chart.vega",
            "chart.vegalite",
            "chart.vg.json",
            "chart.vl.json",
            "architecture.structurizr",
            "architecture.dsl",
            "drawing.drawio",
            "drawing.dio",
            "drawing.drawio.xml",
            "include.iuml",
            "activity.pu",
            "drawing.excalidraw",
            "drawing.excalidraw.json",
            "DRAWING.PIKCHR",
        ] {
            assert_eq!(kind(Path::new(name)), Kind::Text);
        }
    }

    #[test]
    fn document_hints_share_the_registry_and_ambiguous_multisamples_require_content() {
        for (name, format) in [
            ("missing.NKI", Format::Multisample),
            ("missing.IPYNB", Format::Notebook),
            ("missing.GCODE", Format::Toolpath),
            ("missing.VCV", Format::VcvPatch),
            ("missing.VCVSS", Format::VcvPatch),
            ("missing.OTF", Format::Font),
            ("missing.GER", Format::Eda),
            ("missing.DRL", Format::Eda),
            ("missing.XLN", Format::Eda),
            ("missing.POS", Format::Eda),
            ("missing.PLT", Format::Eda),
            ("missing.HPGL", Format::Eda),
            ("missing.KICAD_PCB", Format::Eda),
            ("missing.KICAD_SCH", Format::Eda),
            ("missing.KICAD_PRO", Format::Eda),
            ("missing.KICAD_MOD", Format::Eda),
            ("missing.KICAD_SYM", Format::Eda),
            ("missing.GBRJOB", Format::Eda),
            ("missing.CIR", Format::Eda),
            ("missing.SP", Format::Eda),
            ("missing.SPICE", Format::Eda),
        ] {
            let path = Path::new(name);
            assert_eq!(Format::for_path(path), Some(format));
            assert_eq!(kind(path), Kind::Document(format));
        }
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("instrument.xml");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/multisample/harbor.dspreset");
        std::fs::copy(fixture, &path).unwrap();
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        assert_eq!(Format::for_path(&path), None);
        assert!(!matches!(kind(&path), Kind::Document(Format::Multisample)));
        assert!(matches!(
            load(&path, &AppConfig::default(), &cancelled).unwrap(),
            Loaded::Multisample(_)
        ));
        std::fs::write(&path, "<notes><sample>ordinary XML</sample></notes>").unwrap();
        assert!(matches!(
            load(&path, &AppConfig::default(), &cancelled).unwrap(),
            Loaded::Text(..)
        ));
    }

    #[test]
    fn ltspice_asc_viewer_requires_a_schematic_header() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("sample.asc");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        std::fs::write(
            &path,
            "Version 4
SHEET 1 880 680
WIRE 0 0 32 32
",
        )
        .unwrap();
        assert!(matches!(
            load(&path, &AppConfig::default(), &cancel).unwrap(),
            Loaded::Eda(_)
        ));
        std::fs::write(
            &path,
            "-----BEGIN PGP SIGNATURE-----
Version: GnuPG
",
        )
        .unwrap();
        assert!(!matches!(
            load(&path, &AppConfig::default(), &cancel),
            Ok(Loaded::Eda(_))
        ));
        std::fs::write(
            &path,
            "date Fri Sep 15 12:50:18.871 2023
base hex timestamps absolute
internal events logged
 0.001000 1 123 Rx d 2 01 02
",
        )
        .unwrap();
        assert!(matches!(
            load(&path, &AppConfig::default(), &cancel).unwrap(),
            Loaded::CanCapture(_)
        ));
    }

    #[test]
    fn georeferenced_images_and_grids_open_the_raster_inspector() {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../clip-file-formats/tests/fixtures");
        for name in ["ridge.tif", "ridge.asc"] {
            let file = root.join(name);
            assert!(
                matches!(
                    load(&file, &AppConfig::default(), &false.into()),
                    Ok(Loaded::Reference(_))
                ),
                "{name}"
            );
        }
    }

    #[test]
    fn spice_raw_opens_in_eda_viewer_while_camera_raw_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let spice_raw = dir.path().join("wave.raw");
        std::fs::write(
            &spice_raw,
            "Title: Demo\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tV(out)\tvoltage\nValues:\n 0\t0.0\n\t0.0\n 1\t1.0\n\t5.0\n",
        )
        .unwrap();
        let camera_raw = dir.path().join("photo.raw");
        std::fs::write(&camera_raw, b"II*\0\x08\0\0\0fake tiff").unwrap();
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        assert!(matches!(
            load(&spice_raw, &AppConfig::default(), &cancelled).unwrap(),
            Loaded::Eda(_)
        ));
        assert!(!matches!(
            load(&camera_raw, &AppConfig::default(), &cancelled),
            Ok(Loaded::Eda(_))
        ));
    }

    #[test]
    fn true_type_fonts_open_in_the_interactive_specimen_viewer() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("specimen.TTF");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../little-clip-render/assets/fonts/NotoEmoji-Regular.ttf"),
            &path,
        )
        .unwrap();
        assert!(matches!(
            load(
                &path,
                &AppConfig::default(),
                &std::sync::atomic::AtomicBool::new(false)
            )
            .unwrap(),
            Loaded::Font(_)
        ));
    }

    #[test]
    fn open_type_cff_outlines_open_in_the_interactive_specimen_viewer() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("specimen.OTF");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../little-clip-render/assets/fonts/NotoSansCJK-JP-Regular.ttf"),
            &path,
        )
        .unwrap();
        assert_eq!(&std::fs::read(&path).unwrap()[..4], b"OTTO");
        assert!(matches!(
            load(
                &path,
                &AppConfig::default(),
                &std::sync::atomic::AtomicBool::new(false)
            )
            .unwrap(),
            Loaded::Font(_)
        ));
    }

    #[test]
    fn compressed_web_fonts_open_in_the_specimen_viewer() {
        for extension in ["woff", "woff2"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("tests/fixtures/fonts/latin.{extension}"));
            assert!(matches!(
                load(
                    &path,
                    &AppConfig::default(),
                    &std::sync::atomic::AtomicBool::new(false)
                )
                .unwrap(),
                Loaded::Font(_)
            ));
        }
    }

    #[test]
    fn pinned_geography_uses_the_original_format_and_never_reads_a_replacement() {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("track.geojson");
        std::fs::write(&path, br#"{"type":"Point","coordinates":[-90.0,40.0]}"#).unwrap();
        let file = little_clip_core::kernel_interface::open_content(&path, true).unwrap();
        let moved = scratch.path().join("original");
        std::fs::rename(&path, &moved).unwrap();
        std::fs::write(&path, b"invalid replacement").unwrap();
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        let (loaded, identity) = load_pinned_map(&path, file, &cancelled).unwrap();
        assert!(matches!(loaded, Loaded::Geography(_)));
        assert_eq!(identity.unwrap().path(), moved);
    }

    #[test]
    fn trajectory_files_open_as_geography() {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples");
        let config = AppConfig::default();
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        let open = |path: &Path| load(path, &config, &cancelled).unwrap();
        for file in [
            "horizons/4-Vesta.txt",
            "horizons/Mars-ICRF.json",
            "solar-system/Mars-ICRF.oem",
            "solar-system/Mars-ICRF.xml",
            "solar-system/Example-orbit.csv",
        ] {
            assert!(
                matches!(open(&examples.join(file)), Loaded::Geography(_)),
                "{file}"
            );
            let path = examples.join(file);
            let handle = little_clip_core::kernel_interface::open_content(&path, true).unwrap();
            assert!(
                matches!(
                    load_pinned_map(&path, handle, &cancelled),
                    Ok((Loaded::Geography(_), Some(_)))
                ),
                "{file}"
            );
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("measurements.csv");
        std::fs::write(&path, "date,x,y,z\n2024-01-01,1,2,3\n2024-01-02,4,5,6\n").unwrap();
        assert!(matches!(open(&path), Loaded::Sheet(_)));
    }

    #[test]
    fn clicked_document_position_survives_background_loading() {
        for (fixture, position, label) in [
            (
                "../little-clip-core/tests/fixtures/subtitles/sample.srt",
                super::super::DocumentPosition::SubtitleCue(1),
                "Cue 2",
            ),
            (
                "../little-clip-core/tests/fixtures/subtitles/sample.vtt",
                super::super::DocumentPosition::SubtitleCue(1),
                "Cue 2",
            ),
            (
                "../little-clip-core/tests/fixtures/subtitles/sample.ass",
                super::super::DocumentPosition::SubtitleCue(1),
                "Cue 2",
            ),
            (
                "../little-clip-core/tests/fixtures/subtitles/sample.ssa",
                super::super::DocumentPosition::SubtitleCue(1),
                "Cue 2",
            ),
            (
                "tests/fixtures/notebooks/sample.ipynb",
                super::super::DocumentPosition::NotebookCell(2),
                "Code cell 3",
            ),
            (
                "../little-clip-core/tests/fixtures/ebooks/journey.epub",
                super::super::DocumentPosition::BookChapter(1),
                "Chapter 2 / 2",
            ),
            (
                "tests/fixtures/comic.cbz",
                super::super::DocumentPosition::BookChapter(1),
                "Page 2 / 3",
            ),
            (
                "../little-clip-core/tests/fixtures/geography/harbor.gpx",
                super::super::DocumentPosition::GeographicFeature(1),
                "Ferry route",
            ),
            (
                "../little-clip-core/tests/fixtures/geography/harbor.geojson",
                super::super::DocumentPosition::GeographicFeature(3),
                "Unplaced record",
            ),
            (
                "../little-clip-core/tests/fixtures/geography/harbor.kml",
                super::super::DocumentPosition::GeographicFeature(1),
                "Ferry landing",
            ),
            (
                "../little-clip-core/tests/fixtures/geography/harbor.kmz",
                super::super::DocumentPosition::GeographicFeature(0),
                "Harbor park",
            ),
            (
                "../little-clip-core/tests/fixtures/geography/harbor.tcx",
                super::super::DocumentPosition::GeographicFeature(0),
                "Running",
            ),
            (
                "../little-clip-core/tests/fixtures/geography/survey.rctrk",
                super::super::DocumentPosition::GeographicFeature(0),
                "Dose rate 0.060 µSv/h",
            ),
            (
                "../little-clip-core/tests/fixtures/gcode/frame.gcode",
                super::super::DocumentPosition::ToolpathLine(12),
                "Source line 12",
            ),
            (
                "../little-clip-core/tests/fixtures/multisample/harbor.sfz",
                super::super::DocumentPosition::SampleRegion(0, 1),
                "Bright keys",
            ),
            (
                "../little-clip-core/tests/fixtures/multisample/harbor.sf2",
                super::super::DocumentPosition::SampleRegion(1, 0),
                "Harbor Bass",
            ),
            (
                "tests/fixtures/database/harbor.sqlite",
                super::super::DocumentPosition::DatabaseTable(1),
                "sailings",
            ),
            (
                "../little-clip-core/tests/fixtures/calendar/harbor.ics",
                super::super::DocumentPosition::CalendarEvent(1),
                "Tide watch",
            ),
            (
                "../little-clip-core/tests/fixtures/email/harbor.eml",
                super::super::DocumentPosition::MailAttachment(1),
                "application/octet-stream",
            ),
        ] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(fixture);
            let mut viewers = Viewers::default();
            let ctx = Context::default();
            viewers.open_document_at(path, position);
            finish_loading(&mut viewers, &ctx);
            let output = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        viewers.render_session(
                            ui,
                            &crate::ui_appearance::palette(
                                little_clip_core::config::WorkbenchAppearance::Dark,
                            ),
                            &mut false,
                            &mut Default::default(),
                        )
                    })
                });
            });
            assert!(
                output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text() == label)),
                "{fixture}: {:?}",
                viewers.error
            );
            assert!(viewers.request_close());
        }
    }

    #[test]
    fn stale_archive_card_cannot_select_a_replacement_members_ordinal() {
        use std::io::Write;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("contents.zip");
        let write = |name: &str| {
            let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
            writer
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(name.as_bytes()).unwrap();
            writer.finish().unwrap();
        };
        write("original.txt");
        let directory = super::super::filesystem::read_directory(
            root.path(),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let revision = directory.entries[0].revision;
        write("replacement-with-another-name.txt");
        let ctx = Context::default();
        let mut viewers = Viewers::default();
        viewers.open_document_at(
            path,
            super::super::DocumentPosition::ArchiveMember(0, revision),
        );
        finish_loading(&mut viewers, &ctx);
        assert!(viewers.session.is_none());
        assert!(
            viewers
                .error
                .as_ref()
                .is_some_and(|error| error.contains("changed"))
        );
    }

    #[test]
    fn cancelled_open_stops_before_source_classification_and_document_parsing() {
        let cancelled = std::sync::atomic::AtomicBool::new(true);
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("cancelled.ipynb");
        let result = load(&path, &AppConfig::default(), &cancelled);
        assert!(matches!(result, Err(message) if message.contains("cancelled")));

        assert!(matches!(
            checked_file_kind(&temp.path().join("capture.raw"), 0, &cancelled),
            Err(message) if message.contains("cancelled")
        ));

        // An invalid payload would fail parsing if the viewer discarded the token.
        std::fs::write(&path, b"invalid").unwrap();
        assert!(matches!(
            super::super::notebook::viewer::Viewer::load(&path, &cancelled),
            Err(message) if message.contains("cancelled")
        ));
        assert!(matches!(
            super::super::database::Viewer::load(&path, &cancelled),
            Err(message) if message.contains("cancelled")
        ));
    }

    #[test]
    fn wavpack_routes_to_audio_studio() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/audio/tones.wv");
        assert!(matches!(
            load(&path, &AppConfig::default(), &std::sync::atomic::AtomicBool::new(false)),
            Ok(Loaded::Audio(Some(metadata), _)) if metadata.format == "WV" && metadata.channels == 2
        ));
    }

    #[test]
    fn cancelled_open_cannot_replace_a_new_session() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.txt");
        let second = dir.path().join("second.txt");
        std::fs::write(&first, "first").unwrap();
        std::fs::write(&second, "second").unwrap();
        let ctx = Context::default();
        let mut viewers = Viewers::default();
        viewers.open(first);
        assert!(viewers.request_close());
        viewers.open(second.clone());
        finish_loading(&mut viewers, &ctx);
        assert_eq!(viewers.path.as_ref(), Some(&second));
        assert!(matches!(
            viewers.session,
            Some(ViewerSession::Shared(Studio::Text(_)))
        ));
    }

    #[test]
    fn native_image_formats_keep_sources_and_use_bounded_photo_previews() {
        for (extension, mime) in [
            ("JFIF", "image/jpeg"),
            ("SVGZ", "image/svg+xml"),
            ("JXL", "image/jxl"),
            ("JP2", "image/jp2"),
            ("JPF", "image/jpx"),
            ("J2K", "image/x-jp2-codestream"),
            ("PSD", "image/vnd.adobe.photoshop"),
            ("KRA", "application/x-krita"),
            ("ORA", "image/openraster"),
            ("PCX", "image/x-pcx"),
        ] {
            let vector = extension == "SVGZ";
            if vector
                && std::process::Command::new("rsvg-convert")
                    .arg("--version")
                    .output()
                    .is_err()
            {
                continue;
            }
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(format!("photo.{extension}"));
            let fixture: Option<&[u8]> = match extension {
                "SVGZ" => Some(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../little-clip-core/tests/fixtures/panels.svgz"
                ))),
                "JXL" => Some(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../little-clip-core/tests/fixtures/panels.jxl"
                ))),
                "JP2" => Some(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../little-clip-core/tests/fixtures/panels.jp2"
                ))),
                "JPF" => Some(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../little-clip-core/tests/fixtures/panels.jpf"
                ))),
                "J2K" => Some(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../little-clip-core/tests/fixtures/panels.j2k"
                ))),
                "PSD" => Some(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../little-clip-core/tests/fixtures/layers.psd"
                ))),
                "KRA" => Some(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../little-clip-core/tests/fixtures/layered.kra"
                ))),
                "ORA" => Some(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../little-clip-core/tests/fixtures/layered.ora"
                ))),
                "PCX" => Some(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../little-clip-core/tests/fixtures/panels.pcx"
                ))),
                _ => None,
            };
            if let Some(bytes) = fixture {
                std::fs::write(&path, bytes).unwrap();
            } else {
                image::RgbImage::from_pixel(64, 32, image::Rgb([40, 80, 120]))
                    .save_with_format(&path, image::ImageFormat::Jpeg)
                    .unwrap();
            }
            let original = std::fs::read(&path).unwrap();
            if extension == "JFIF" {
                assert!(original.windows(5).any(|bytes| bytes == b"JFIF\0"));
            }
            let directory = super::super::filesystem::read_directory(
                dir.path(),
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap();
            let entry = directory
                .entries
                .iter()
                .find(|entry| entry.path == path)
                .unwrap();
            assert!(entry.is_photo());
            assert_eq!(little_clip_core::item::guess_image_mime(&path), mime);
            let metadata = super::super::gallery::metadata::probe(&path, entry.revision).unwrap();
            assert_eq!((metadata.width, metadata.height), (64, 32));
            let thumbnail = super::super::gallery::thumbnail::load(
                &path,
                16,
                1,
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap();
            assert_eq!((thumbnail.width, thumbnail.height), (16, 8));
            let Loaded::Image(data, _, None, None) = load(
                &path,
                &AppConfig::default(),
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap() else {
                panic!("Expected native image session")
            };
            let state = ImagePreviewState::from_decoded(
                data,
                Some(path.clone()),
                "Format fixture".into(),
                &Default::default(),
            );
            assert_eq!(state.is_svg, vector);
            assert_eq!(state.current_rgba.dimensions(), (64, 32));
            assert_eq!(std::fs::read(path).unwrap(), original);
        }
    }

    #[test]
    fn unsaved_image_close_requires_discard_and_preserves_source_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.png");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([40, 80, 120, 255]))
            .save(&path)
            .unwrap();
        let original = std::fs::read(&path).unwrap();
        let Loaded::Image(data, source, None, None) = load(
            &path,
            &AppConfig::default(),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap() else {
            panic!("image route")
        };
        let mut state = ImagePreviewState::from_decoded(
            data,
            Some(path.clone()),
            "source".into(),
            &AppConfig::default(),
        )
        .with_file_source(source);
        state.mark_pixels_changed();
        let mut viewers = Viewers {
            session: Some(ViewerSession::Shared(Studio::Image(Box::new(state)))),
            path: Some(path.clone()),
            ..Viewers::default()
        };
        assert!(!viewers.request_close());
        assert!(viewers.confirm_close);
        assert!(viewers.active());
        viewers.clear();
        assert!(!viewers.active());
        assert_eq!(std::fs::read(path).unwrap(), original);
    }

    #[test]
    fn opens_camera_raw_in_picture_studio() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("camera.dng");
        std::fs::write(
            &path,
            include_bytes!("../../../little-clip-core/tests/fixtures/raw/oriented-preview.dng"),
        )
        .unwrap();
        let loaded = load(
            &path,
            &AppConfig::default(),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let Loaded::Image(_, source, None, None) = loaded else {
            panic!("expected Picture Studio");
        };
        assert_eq!(source.path(), path);
    }

    #[test]
    fn oversized_image_is_rejected_before_decode_and_unsupported_routes_externally() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("large.png");
        std::fs::File::create(&image)
            .unwrap()
            .set_len(64 * 1024 * 1024 + 1)
            .unwrap();
        assert!(
            load(
                &image,
                &AppConfig::default(),
                &std::sync::atomic::AtomicBool::new(false)
            )
            .is_err()
        );
        let unknown = dir.path().join("data.unknown");
        std::fs::write(&unknown, [0, 255, 0, 1]).unwrap();
        assert!(matches!(
            load(
                &unknown,
                &AppConfig::default(),
                &std::sync::atomic::AtomicBool::new(false)
            )
            .unwrap(),
            Loaded::External
        ));
    }

    #[test]
    fn office_template_and_sheet_route_to_their_own_viewers() {
        let fixtures =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../little-clip-core/tests/fixtures/office");
        let config = AppConfig::default();
        let token = std::sync::atomic::AtomicBool::new(false);
        let template = fixtures.join("preview.dotx");
        assert!(matches!(
            load(&template, &config, &token),
            Ok(Loaded::OfficePdf { original_path, .. }) if original_path == template
        ));
        let sheet = fixtures.join("forecast.ots");
        assert!(matches!(
            load(&sheet, &config, &token),
            Ok(Loaded::Sheet(data)) if data.sheets[0].cell(0, 0) == "Native office preview sample"
        ));
    }

    #[test]
    fn office_document_loads_in_file_manager_viewers() {
        let dir = tempfile::tempdir().unwrap();
        let rtf_path = dir.path().join("document.rtf");
        std::fs::write(
            &rtf_path,
            b"{\\rtf1\\ansi\\deff0 {\\fonttbl {\\f0 Courier;}}\\f0\\fs24 Hello \\b File Manager!\\b0\\par Content paragraph.}",
        )
        .unwrap();

        let ctx = egui::Context::default();
        let mut viewers = Viewers::default();
        viewers.open(rtf_path.clone());
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while viewers.loading.is_some() {
            viewers.poll(&ctx);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            matches!(
                viewers.session,
                Some(ViewerSession::Shared(Studio::Pdf(_)))
                    | Some(ViewerSession::Shared(Studio::Text(_)))
            ),
            "expected Pdf or Text viewer session for office document"
        );
        assert_eq!(viewers.path.as_ref(), Some(&rtf_path));
        assert!(viewers.request_close());
        assert!(!viewers.active());
    }

    #[test]
    fn viewer_loading_debounces_and_active_studio_never_shifts_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("note.txt");
        std::fs::write(&file, b"hello viewer").unwrap();

        let ctx = egui::Context::default();
        clip_ui::ui_ext::configure_workbench_style(&ctx);
        let palette =
            crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
        let mut viewers = Viewers::default();
        let mut copies = crate::file_manager::preview_copy::Copies::default();
        viewers.open(file.clone());
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while viewers.loading.is_some() {
            viewers.poll(&ctx);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }

        let mut render = |v: &mut Viewers, time: f64| -> (egui::Rect, egui::FullOutput) {
            let mut body_rect = egui::Rect::NOTHING;
            let output = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 500.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            body_rect = ui.available_rect_before_wrap();
                            v.ui(ui, &palette, &mut copies);
                        });
                    });
                },
            );
            (body_rect, output)
        };

        let (idle_rect, _) = render(&mut viewers, 1.0);
        viewers.error = Some("Transient export failure".into());
        let _ = render(&mut viewers, 1.1);
        let (error_rect, error_out) = render(&mut viewers, 1.2);
        assert_eq!(error_rect, idle_rect);
        assert!(error_out.shapes.iter().any(|clipped| {
            matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.text().contains("Transient export failure"))
        }));
    }

    #[test]
    fn internal_document_navigation_opens_target_and_guards_unsaved_edits() {
        let dir = tempfile::tempdir().unwrap();
        let content = dir.path().join("content");
        let first = content.join("webdev.md");
        let second = content.join("Engineering/Engineering.md");
        std::fs::create_dir_all(first.parent().unwrap()).unwrap();
        std::fs::create_dir_all(second.parent().unwrap()).unwrap();
        std::fs::write(&first, "# First\n[Eng](/engineering/engineering)\n").unwrap();
        std::fs::write(&second, "# Engineering\nSecond body.\n").unwrap();

        let ctx = egui::Context::default();
        let mut viewers = Viewers::default();
        viewers.open(first.clone());
        finish_loading(&mut viewers, &ctx);
        assert_eq!(viewers.path.as_ref(), Some(&first));

        // Reject unpublished links before loading, then retry in an ordinary folder.
        viewers.set_markdown_asset_context(super::super::search::PreviewContext::empty_results());
        viewers.navigate_to_document(second.clone().into());
        assert!(viewers.loading.is_none());
        assert_eq!(viewers.path.as_ref(), Some(&first));
        assert!(
            viewers
                .error
                .as_deref()
                .unwrap()
                .contains("outside published search results")
        );
        viewers.set_markdown_asset_context(Default::default());
        viewers.navigate_to_document(second.clone().into());
        finish_loading(&mut viewers, &ctx);
        assert_eq!(viewers.path.as_ref(), Some(&second));
        let Some(ViewerSession::Shared(Studio::Text(state))) = &viewers.session else {
            panic!("expected Text viewer session for target markdown");
        };
        assert_eq!(state.path(), second);

        // Escape-cancelling an unsaved-edits confirmation clears any pending link target
        // so a later close/discard returns to the folder instead of navigating there.
        viewers.confirm_close = true;
        viewers.pending_navigation_target = Some((first.clone().into(), None));
        let mut copies = crate::file_manager::preview_copy::Copies::default();
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640.0, 480.0),
                )),
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = viewers.ui(ui, &AppPalette::default(), &mut copies);
                });
            },
        );
        out.textures_delta.clear();
        assert!(!viewers.confirm_close);
        assert!(viewers.pending_navigation_target.is_none());

        assert!(viewers.request_close());
        assert!(!viewers.active());
    }
}
