#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "Process fixtures run subprocesses and test the production runner independently"
    )
)]
//! Shared desktop UI, studio viewers, and workbench application (`clip-workbench`).

// The no-std pest derive shared with the DBML parser emits absolute alloc paths.
extern crate alloc;
use eframe::egui;
use little_clip_core::config::WorkbenchAppearance;
use little_clip_core::diagram::Format as DiagramFormat;
use little_clip_core::ipc::{IpcRequest, IpcResponse};
use little_clip_core::palette::AppPalette;
use little_clip_core::presentation::{
    midi::MidiData,
    model3d::is_3d_model_file,
    network_preview::{NetworkPreview, detect_network_preview},
    spreadsheet::{
        SpreadsheetData, detect_csv_text, is_spreadsheet_file, load_spreadsheet,
        looks_like_csv_text,
    },
    timestamps::detect_timestamp,
    units::detect_unit_conversion,
};
use little_clip_core::{
    AppConfig, BackgroundJobs, ClipItem, ClipPayload, JobError, JobTicket, SlotId, SlotManager,
};
use little_clip_ops::pipeline::recipes::{find_recipe_by_name, load_all_recipes};
use little_clip_ops::pipeline::types::{NodeKind, Recipe};
use little_clip_ops::{OpDescriptor, get_applicable_ops};
use little_clip_render::{SCREEN_HEIGHT, SCREEN_WIDTH, ScreenRenderer};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::Duration;

mod appearance_sync;
mod canvas;
mod component_gallery;
mod popup;
mod rolling_audio_strip;
mod script_editor;
pub mod shell;
mod state_sync;
mod tools;
mod workbench;
pub mod worker_cli;

pub use clip_studios::{
    ansi, audio_preview, barcode_worker, binary_diff_view, conversion_decode_worker, desktop_ipc,
    diff_view, file_source, image_preview, midi_view, model3d_view, onnx_runtime, pdf_view,
    splat_view, spreadsheet_view, subtitle_view, text_preview, ui_ext,
};
pub use clip_ui::{hex_to_c32, hex_to_c32_alpha, icons, ui_appearance, ui_tabs};

const MAX_INLINE_MARKDOWN_CLASSIFICATION_BYTES: usize = 64 * 1024;
const MAX_INLINE_TEXT_ROUTING_BYTES: usize = 64 * 1024;
const MAX_FILE_PATH_TEXT_BYTES: usize = 4096;

fn is_large_text_payload(item: &ClipItem) -> bool {
    matches!(&item.payload, ClipPayload::Text(text) | ClipPayload::Markdown(text) if text.len() > MAX_FILE_PATH_TEXT_BYTES)
}

fn bounded_item_file_path(item: &ClipItem) -> Option<PathBuf> {
    (!is_large_text_payload(item))
        .then(|| item.file_path())
        .flatten()
}

use appearance_sync::AppearanceSync;
use audio_preview::AudioPreviewState;
use binary_diff_view::BinaryDiffViewState;
use canvas::*;
use diff_view::DiffViewerState;
use icons::Icon;
use image_preview::{DecodedImageData, ImagePreviewState};
use little_clip_ops::binary_diff::resolve_binary_diff_pair;
use little_clip_ops::diff::{
    DiffDisplayMode, is_image_path, resolve_diff_pair, resolve_diff_target,
};
use midi_view::MidiViewerState;
pub use model3d_view::Model3dViewerState;
use pdf_view::PdfEditorState;
use rolling_audio_strip::{RollingAudioAction, RollingAudioStripState};
pub use shell::*;
use spreadsheet_view::SpreadsheetViewerState;
use text_preview::{TextPreviewData, TextPreviewState};
pub use ui_ext::*;
use workbench::{
    ClipboardSelection, DaemonMutation, DaemonMutationKind, MirrorJob, PaletteDiscovery,
    PaletteOpsJob,
};

/// Primary navigation view tabs in the desktop workbench.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkbenchView {
    /// Command palette for searching and executing transform operations and recipes.
    Palette,
    /// Interactive visual node pipeline recipe editor.
    NodeMachine,
    /// Automated action trigger rules configuration.
    AutoActions,
    Tools(tools::Category),
}

fn update_palette_search_focus(
    ctx: &egui::Context,
    response: &egui::Response,
    needs_focus: &mut bool,
    audio_region_active: bool,
    activate_from_audio: bool,
) {
    if audio_region_active {
        if response.has_focus() {
            ctx.memory_mut(|memory| memory.surrender_focus(response.id));
        }
        if activate_from_audio {
            response.request_focus();
        }
        *needs_focus = false;
    } else if *needs_focus {
        response.request_focus();
        *needs_focus = false;
    }
}

fn show_workbench_footer(
    ui: &mut egui::Ui,
    view: WorkbenchView,
    status_msg: &mut ui_ext::StatusToast,
    palette: &AppPalette,
) -> egui::Rect {
    let captions_rect = workbench_footer_hint(ui, view, palette);
    status_msg.render_overlay(
        ui.ctx(),
        ui.scope_id().with("workbench_status"),
        egui::Align2::CENTER_BOTTOM,
        egui::vec2(
            0.0,
            captions_rect.top() - ui.ctx().content_rect().bottom() - ui_ext::SPACE_SM,
        ),
        ui_ext::feedback_time(),
        palette,
    );
    captions_rect
}

const PALETTE_COMPACT_HEIGHT: f32 = 148.0;

fn workbench_footer_hint(
    ui: &mut egui::Ui,
    view: WorkbenchView,
    palette: &AppPalette,
) -> egui::Rect {
    // Reserve the remaining space for the search field and selectable actions.
    if view == WorkbenchView::Palette && ui.available_height() < PALETTE_COMPACT_HEIGHT {
        return egui::Rect::from_min_size(ui.max_rect().left_bottom(), egui::Vec2::ZERO);
    }
    let hint = match view {
        WorkbenchView::Palette => {
            "[Enter] Execute & Paste  |  [F3 / Tab] Node Flows  |  [Esc] Dismiss"
        }
        WorkbenchView::NodeMachine => {
            "[Right/Mid Drag] Pan Canvas  |  [Scroll] Zoom  |  [F1] Quick Palette  |  [Esc] Dismiss"
        }
        WorkbenchView::Tools(_) => {
            return egui::Rect::from_min_size(ui.max_rect().left_bottom(), egui::Vec2::ZERO);
        }
        WorkbenchView::AutoActions => "[Click] Toggle Setting  |  [Esc] Dismiss",
    };
    let wrap_width = ui.available_width().max(1.0);
    let hint_galley = ui.fonts_mut(|fonts| {
        fonts.layout(
            hint.to_owned(),
            egui::FontId::proportional(BODY_FONT_SIZE),
            hex_to_c32(&palette.colors.text_muted),
            wrap_width,
        )
    });
    let footer_height = (hint_galley.size().y + 1.0 + 2.0 * ui_ext::FOOTER_INSET_Y).ceil();
    let mut captions_rect = egui::Rect::NOTHING;
    egui::Panel::bottom("workbench_footer_panel")
        .show_separator_line(false)
        .exact_size(footer_height)
        .frame(
            egui::Frame::NONE.inner_margin(egui::Margin::from(egui::vec2(
                0.0,
                crate::ui_ext::FOOTER_INSET_Y,
            ))),
        )
        .show(ui, |ui| {
            let separator_y = ui.cursor().min.y + 0.5;
            ui.painter().hline(
                ui.min_rect().x_range(),
                separator_y,
                egui::Stroke::new(
                    1.0_f32,
                    ui_appearance::WorkbenchColors::from_palette(palette).border_subtle,
                ),
            );
            ui.add_space(1.0);
            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), hint_galley.size().y),
                egui::Sense::hover(),
            );
            ui.painter()
                .galley(rect.min, hint_galley.clone(), egui::Color32::PLACEHOLDER);
            captions_rect = captions_rect.union(rect);
        });
    captions_rect
}

/// Action item displayed in the command palette search list.
#[derive(Clone)]
enum PaletteAction {
    /// Built-in Rust transformation operation.
    Op(OpDescriptor),
    /// Configured visual pipeline recipe.
    Recipe(Recipe),
}

impl PaletteAction {
    fn label(&self) -> &str {
        match self {
            PaletteAction::Op(op) => op.label,
            PaletteAction::Recipe(r) => &r.name,
        }
    }

    fn category(&self) -> &str {
        match self {
            PaletteAction::Op(op) => op.category,
            PaletteAction::Recipe(_) => "Recipe",
        }
    }

    fn description(&self) -> &str {
        match self {
            PaletteAction::Op(op) => op.description,
            PaletteAction::Recipe(r) => &r.description,
        }
    }
}

struct InAppPromptState {
    recipe_name: String,
    message: String,
    input_text: String,
    first_frame: bool,
}

enum StartupFileLoad {
    Timeline(Option<PathBuf>),
    Sheet(PathBuf),
    Text(PathBuf),
    Midi(PathBuf),
}

enum SpreadsheetLoadSource {
    File(PathBuf),
    Text { content: Arc<String>, title: String },
}

use clip_studios::StudioSession as Studio;
enum ViewerSession {
    Shared(Studio),
    BinaryDiff(BinaryDiffViewState),
    ImageLoading(ImageLoadJob),
    Text(TextPreviewState),
    ComponentGallery(component_gallery::ComponentGalleryState),
}

fn scene_file_viewer(path: PathBuf, config: &AppConfig) -> ViewerSession {
    if little_clip_scene::is_splat_file(&path) {
        ViewerSession::Shared(Studio::Scene(Box::new(
            splat_view::SplatViewerState::from_file(path).with_config(config.model3d.clone()),
        )))
    } else {
        ViewerSession::Shared(Studio::Model(
            Model3dViewerState::from_file(path).with_config(config.model3d.clone()),
        ))
    }
}

fn gallery_request_to_viewer_session(
    request: component_gallery::GalleryOpenRequest,
    config: &AppConfig,
) -> ViewerSession {
    match request {
        component_gallery::GalleryOpenRequest::Image(source) => {
            ViewerSession::Shared(Studio::Image(Box::new(ImagePreviewState::from_decoded(
                source.as_ref().clone(),
                None,
                "Gallery image".to_owned(),
                config,
            ))))
        }
        component_gallery::GalleryOpenRequest::Text(source) => ViewerSession::Text(
            TextPreviewState::from_data(source, Some("Gallery text".to_owned()), config),
        ),
        component_gallery::GalleryOpenRequest::Spreadsheet(source) => ViewerSession::Shared(
            Studio::Sheet(SpreadsheetViewerState::from_shared(source, None)),
        ),
        component_gallery::GalleryOpenRequest::Midi(source) => ViewerSession::Shared(Studio::Midi(
            MidiViewerState::from_shared(source, None, "Gallery MIDI".to_owned()),
        )),
        component_gallery::GalleryOpenRequest::Model3d(source) => ViewerSession::Shared(
            Studio::Model(Model3dViewerState::from_shared_model(source, None)),
        ),
        component_gallery::GalleryOpenRequest::Audio(source, path, file_guard) => {
            ViewerSession::Shared(Studio::Audio(Box::new(
                AudioPreviewState::from_completed_source_with_file_guard(
                    path,
                    "Gallery audio".to_owned(),
                    None,
                    source,
                    file_guard,
                ),
            )))
        }
        component_gallery::GalleryOpenRequest::Pdf(path, raster) => ViewerSession::Shared(
            Studio::Pdf(PdfEditorState::from_shared_page_raster(path, raster).into()),
        ),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ImageSessionKey {
    ClipboardItem(uuid::Uuid),
    File { path: PathBuf, revision: Vec<u8> },
}

fn show_viewer_panel(root: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(root.visuals().panel_fill))
        .show(root, contents);
}

pub(crate) fn is_office_document_clip_item(
    item: &ClipItem,
    path: Option<&std::path::Path>,
) -> bool {
    path.is_some_and(little_clip_core::document::is_office_document)
        || matches!(
            &item.payload,
            little_clip_core::ClipPayload::Image { mime, .. }
                if little_clip_core::document::is_office_mime(mime)
        )
}

fn is_pdf_clip_item(item: &ClipItem, path: Option<&std::path::Path>) -> bool {
    path.is_some_and(little_clip_core::pdf::is_pdf_path)
        || matches!(
            &item.payload,
            little_clip_core::ClipPayload::Image { mime, .. }
                if mime.eq_ignore_ascii_case("application/pdf")
        )
}

type SpreadsheetLoadJob = (
    JobTicket,
    SpreadsheetLoadReceiver,
    Option<(Arc<String>, String)>,
);

type SpreadsheetLoadReceiver =
    little_clip_core::jobs::JobReceiver<Result<SpreadsheetLoadResult, String>>;

enum SpreadsheetLoadResult {
    Sheet(SpreadsheetData, Option<PathBuf>),
    OpenMap(PathBuf),
}
type MidiLoad = (MidiData, PathBuf, Vec<u8>);
type MidiLoadReceiver = little_clip_core::jobs::JobReceiver<Result<MidiLoad, String>>;

pub(crate) enum OfficeLoadResult {
    Pdf {
        pdf_path: PathBuf,
        workspace: little_clip_core::staging::TemporaryWorkspace,
        title: String,
    },
    Markdown(Box<TextPreviewState>),
}

type OfficeDocLoadReceiver = little_clip_core::jobs::JobReceiver<Result<OfficeLoadResult, String>>;

enum ImageLoadSource {
    File(PathBuf),
    ItemFile {
        path: PathBuf,
        mime: String,
        title: String,
    },
    Bytes {
        bytes: Vec<u8>,
        mime: String,
        path: Option<PathBuf>,
        title: String,
    },
}

impl ImageLoadSource {
    fn from_item(item: &ClipItem, image_path: Option<PathBuf>) -> Result<Self, String> {
        if let ClipPayload::Image {
            bytes, mime, path, ..
        } = &item.payload
        {
            let title = if item.title.is_empty() {
                path.as_ref()
                    .and_then(|path| path.file_name())
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Image Preview".to_string())
            } else {
                item.title.clone()
            };
            if !bytes.is_empty() {
                // ClipPayload owns Vec bytes. Copy only the encoded payload once;
                // decoding, metadata extraction and pixel copies run on the worker.
                return Ok(Self::Bytes {
                    bytes: bytes.clone(),
                    mime: mime.clone(),
                    path: path.clone(),
                    title,
                });
            }
            if let Some(path) = path {
                return Ok(Self::ItemFile {
                    path: path.clone(),
                    mime: mime.clone(),
                    title,
                });
            }
        }
        image_path
            .map(Self::File)
            .ok_or_else(|| "Item payload does not contain a recognizable image".to_string())
    }

    fn decode(
        self,
        item_key: Option<ImageSessionKey>,
        reusable: &[ImageSessionKey],
    ) -> Result<ImageLoadResult, String> {
        match self {
            Self::File(path) => {
                let title = image_title_for_path(&path);
                let mime = little_clip_core::item::guess_image_mime(&path);
                decode_image_file(path, mime, title, item_key, reusable)
            }
            Self::ItemFile { path, mime, title } => {
                decode_image_file(path, mime, title, item_key, reusable)
            }
            Self::Bytes {
                bytes,
                mime,
                path,
                title,
            } => {
                let data = DecodedImageData::from_bytes(bytes, mime, path.clone())?;
                Ok(ImageLoadResult::Decoded {
                    data: Box::new(data),
                    path,
                    title,
                    key: item_key,
                })
            }
        }
    }
}

fn decode_image_file(
    path: PathBuf,
    mime: String,
    title: String,
    item_key: Option<ImageSessionKey>,
    reusable: &[ImageSessionKey],
) -> Result<ImageLoadResult, String> {
    use little_clip_core::{file_source::FileSource, kernel_interface, raw_image};
    use std::io::Read;

    let input = kernel_interface::open_content(&path, true)
        .map_err(|error| format!("Failed to read file {}: {error}", path.display()))?;
    let observed = FileSource::capture_file(&input)?;
    let key = item_key.unwrap_or_else(|| ImageSessionKey::File {
        path: path.clone(),
        revision: observed.revision_key(),
    });
    let validate_name = || {
        if FileSource::capture(&path)? != observed {
            Err("Image source changed during loading".to_owned())
        } else {
            Ok(())
        }
    };
    if reusable.contains(&key) {
        validate_name()?;
        return Ok(ImageLoadResult::Reuse(key));
    }

    let mut limit = 128 * 1024 * 1024;
    if raw_image::is_raw_image_path(&path) {
        limit = limit.min(raw_image::DEVELOP_MAX_BYTES);
    }
    let mut bytes = Vec::new();
    (&input)
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Failed to read file {}: {error}", path.display()))?;
    if bytes.len() > limit {
        return Err(format!("Image source exceeds the {limit}-byte read limit"));
    }
    let data = DecodedImageData::from_bytes(bytes, mime, Some(path.clone()))?;
    observed.check_file(&input)?;
    validate_name()?;
    Ok(ImageLoadResult::Decoded {
        data: Box::new(data),
        path: Some(path),
        title,
        key: Some(key),
    })
}

enum ImageLoadResult {
    Reuse(ImageSessionKey),
    Decoded {
        data: Box<DecodedImageData>,
        path: Option<PathBuf>,
        title: String,
        key: Option<ImageSessionKey>,
    },
}

fn image_title_for_path(path: &std::path::Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Image Preview".to_string())
}

struct ImageLoadJob {
    ticket: JobTicket,
    receiver: little_clip_core::jobs::JobReceiver<Result<ImageLoadResult, String>>,
}

enum TextPreviewLoadResult {
    Preview(Box<TextPreviewState>),
    Editor(Box<clip_studios::text_editor::TextSession>),
    OpenMap(PathBuf),
    OpenLocation(String),
    OpenClipboardFile(PathBuf),
    OpenClipboardImage(uuid::Uuid, PathBuf),
    OpenClipboardAudio(PathBuf, String),
    TrySpreadsheet(Arc<String>, String),
    UnsupportedFile,
}
impl TextPreviewLoadResult {
    fn clipboard(
        content: Arc<String>,
        title: Option<String>,
        config: &AppConfig,
        preferred: Option<DiagramFormat>,
    ) -> Self {
        use clip_studios::text_editor::TextSession;
        let editor = match preferred {
            Some(format) => {
                TextSession::from_clipboard_as(content.clone(), title.clone(), config, format)
            }
            None => TextSession::from_clipboard(content.clone(), title.clone(), config),
        };
        if let Some(editor) = editor {
            Self::Editor(Box::new(editor))
        } else {
            Self::Preview(Box::new(TextPreviewState::from_data(
                TextPreviewData::from_text(content),
                title,
                config,
            )))
        }
    }
}

struct TextPreviewLoadJob {
    ticket: JobTicket,
    receiver: little_clip_core::jobs::JobReceiver<Result<TextPreviewLoadResult, String>>,
}

struct RollingEditorLoadJob {
    task: little_clip_core::jobs::task::Task<Result<audio_preview::PreparedAudioSlice, String>>,
    editor: String,
    title: String,
    ready: Option<Result<audio_preview::PreparedAudioSlice, String>>,
}

impl ImageLoadJob {
    fn new(source: ImageLoadSource) -> Self {
        Self::new_with_key(source, None, Vec::new())
    }

    fn new_with_key(
        source: ImageLoadSource,
        key: Option<ImageSessionKey>,
        reusable: Vec<ImageSessionKey>,
    ) -> Self {
        let (ticket, receiver) = BackgroundJobs::global()
            .submit(Duration::from_secs(30), move || {
                source.decode(key, &reusable)
            });
        Self { ticket, receiver }
    }
}

impl Drop for ImageLoadJob {
    fn drop(&mut self) {
        self.ticket.cancel();
    }
}

impl TextPreviewLoadJob {
    fn route_clipboard(content: String, title: String, item: Option<ClipItem>) -> Self {
        let (ticket, receiver) =
            BackgroundJobs::global().submit(Duration::from_secs(30), move || {
                if let Some(item) = item {
                    if let Some(path) = item.audio_path() {
                        return Ok(TextPreviewLoadResult::OpenClipboardAudio(path, title));
                    }
                    let path = bounded_item_file_path(&item);
                    if !is_pdf_clip_item(&item, path.as_deref())
                        && !is_office_document_clip_item(&item, path.as_deref())
                        && let Some(image_path) = item.image_path()
                    {
                        return Ok(TextPreviewLoadResult::OpenClipboardImage(
                            item.id, image_path,
                        ));
                    }
                    if let Some(path) = path {
                        return Ok(TextPreviewLoadResult::OpenClipboardFile(path));
                    }
                } else {
                    let path = std::path::Path::new(content.trim());
                    if path.is_file() {
                        return Ok(TextPreviewLoadResult::OpenClipboardFile(path.to_owned()));
                    }
                }
                if little_clip_core::geography::places::resolve(&content).is_some() {
                    return Ok(TextPreviewLoadResult::OpenLocation(
                        content.trim().to_owned(),
                    ));
                }
                Ok(TextPreviewLoadResult::TrySpreadsheet(
                    Arc::new(content),
                    title,
                ))
            });
        Self { ticket, receiver }
    }

    fn from_file(path: PathBuf, config: AppConfig, allow_map: bool, require_text: bool) -> Self {
        let (ticket, receiver) =
            BackgroundJobs::global().submit(Duration::from_secs(30), move || {
                if allow_map && is_trajectory_file(&path)? {
                    return Ok(TextPreviewLoadResult::OpenMap(path));
                }
                if require_text && !little_clip_ops::is_text_file(&path) {
                    return Ok(TextPreviewLoadResult::UnsupportedFile);
                }
                let preview = TextPreviewState::from_file(&path, &config).ok_or_else(|| {
                    format!("Could not read or prepare text file {}", path.display())
                })?;
                // Recheck the loaded source. A palette hint can be incomplete or stale.
                if little_clip_core::diagram::Format::from_source_path(&path, &preview.content)
                    .is_some()
                {
                    let session = clip_studios::text_editor::TextSession::from_modal_preview(
                        preview, &config,
                    )?;
                    Ok(TextPreviewLoadResult::Editor(Box::new(session)))
                } else {
                    Ok(TextPreviewLoadResult::Preview(Box::new(preview)))
                }
            });
        Self { ticket, receiver }
    }

    fn from_text(
        content: Arc<String>,
        title: Option<String>,
        config: AppConfig,
        preferred: Option<DiagramFormat>,
    ) -> Self {
        let (ticket, receiver) =
            BackgroundJobs::global().submit(Duration::from_secs(30), move || {
                Ok(TextPreviewLoadResult::clipboard(
                    content, title, &config, preferred,
                ))
            });
        Self { ticket, receiver }
    }
}

fn is_trajectory_file(path: &std::path::Path) -> Result<bool, String> {
    little_clip_core::geography::trajectory::Trajectory::has_file_header(
        path,
        &std::sync::atomic::AtomicBool::new(false),
    )
}

impl Drop for TextPreviewLoadJob {
    fn drop(&mut self) {
        self.ticket.cancel();
    }
}

struct WorkbenchApp {
    #[cfg(feature = "docs")]
    example: bool,
    vector_runtime: Option<clip_ui::vectors::Runtime>,
    state: Arc<SlotManager>,
    state_rx: Receiver<Result<Arc<SlotManager>, String>>,
    state_loaded: bool,
    daemon_mutation: Option<DaemonMutation>,
    startup_comparison: Option<bool>,
    view: WorkbenchView,
    tools: tools::Tools,
    canvas_state: NodeCanvasState,
    recipes: Vec<Recipe>,
    search_query: String,
    palette_search_needs_focus: bool,
    selected_action_index: usize,
    selected_slots: Vec<SlotId>,
    inspector_text_preview_cache: Option<InspectorTextPreviewCache>,
    status_msg: ui_ext::StatusToast,
    appearance_sync: AppearanceSync,
    renderer: Option<ScreenRenderer>,
    mirror_job: Option<MirrorJob>,
    mirror_error: Option<String>,
    mirror_animated: bool,
    native_mirror_mode: Option<shell::native_mirror::MirrorPresentation>,
    native_mirror_data: Option<shell::native_mirror::NativeMirrorData>,
    palette_ops: Option<(ClipboardSelection, PaletteDiscovery)>,
    palette_ops_job: Option<PaletteOpsJob>,
    ui_palette: AppPalette,
    mirror_texture: Option<egui::TextureHandle>,
    dirty_mirror: bool,
    in_app_prompt: Option<InAppPromptState>,
    viewer: Option<ViewerSession>,
    active_image_key: Option<ImageSessionKey>,
    retained_image_session: Option<(ImageSessionKey, Box<ImagePreviewState>)>,
    pending_image_close: bool,
    timeline_load: Option<workbench::TimelineLoad>,
    leave_studio: Option<workbench::Leave>,
    startup_viewers: VecDeque<ViewerSession>,
    startup_file_loads: VecDeque<StartupFileLoad>,
    image_load_job: Option<ImageLoadJob>,
    text_load_job: Option<TextPreviewLoadJob>,
    linked_document: Option<clip_studios::text_preview::MarkdownNavigation>,
    link_back: Option<clip_studios::text_preview::MarkdownNavigation>,
    spreadsheet_load_job: Option<SpreadsheetLoadJob>,
    midi_load_job: Option<(JobTicket, MidiLoadReceiver)>,
    pub(crate) office_load_job: Option<(JobTicket, OfficeDocLoadReceiver)>,
    rolling_editor_job: Option<RollingEditorLoadJob>,
    rolling_audio_strip: Option<RollingAudioStripState>,
    dragging_slot: Option<SlotId>,
    config: AppConfig,
    appearance_applied: bool,
}

#[derive(Debug, Clone)]
struct InspectorTextPreviewCache {
    selected_slots: Vec<SlotId>,
    selected_item_ids: Vec<Option<uuid::Uuid>>,
    text_preview: Option<(SlotId, Option<PathBuf>, bool)>,
    spreadsheet_slot: Option<SlotId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkbenchEscapeRoute {
    Handled,
    StopAudio,
    ReturnToPalette,
    CloseWorkbench,
}

fn route_workbench_escape(
    view: &mut WorkbenchView,
    canvas_state: &mut NodeCanvasState,
    palette_search_needs_focus: &mut bool,
    audio_region_active: bool,
) -> WorkbenchEscapeRoute {
    if *view == WorkbenchView::NodeMachine
        && (canvas_state.catalog_open
            || canvas_state.save_dialog_open
            || canvas_state.dragging_from.is_some())
    {
        if canvas_state.catalog_open {
            canvas_state.catalog_open = false;
        } else if canvas_state.save_dialog_open {
            canvas_state.save_dialog_open = false;
        } else {
            canvas_state.dragging_from = None;
        }
        WorkbenchEscapeRoute::Handled
    } else if audio_region_active {
        WorkbenchEscapeRoute::StopAudio
    } else if *view != WorkbenchView::Palette {
        *view = WorkbenchView::Palette;
        *palette_search_needs_focus = true;
        WorkbenchEscapeRoute::ReturnToPalette
    } else {
        WorkbenchEscapeRoute::CloseWorkbench
    }
}

struct AutoActionsLayout {
    header: egui::Rect,
    subtitle: egui::Rect,
    card: egui::Rect,
    checkbox: egui::Rect,
    status: egui::Rect,
    explanation: egui::Rect,
    behavior: egui::Rect,
}

impl Default for AutoActionsLayout {
    fn default() -> Self {
        Self {
            header: egui::Rect::NOTHING,
            subtitle: egui::Rect::NOTHING,
            card: egui::Rect::NOTHING,
            checkbox: egui::Rect::NOTHING,
            status: egui::Rect::NOTHING,
            explanation: egui::Rect::NOTHING,
            behavior: egui::Rect::NOTHING,
        }
    }
}

/// Neutral secondary treatment for contextual previews, editors, and copy actions.
fn contextual_palette_action_button<'a>(
    icon: Option<Icon>,
    label: impl Into<String>,
    palette: &AppPalette,
) -> crate::ui_ext::StyledButton<'a> {
    clip_ui::buttons::ButtonRole::Secondary.button_with_icon(icon, label, palette)
}

fn render_auto_actions(
    ui: &mut egui::Ui,
    config: &mut AppConfig,
    palette: &AppPalette,
) -> (Option<bool>, AutoActionsLayout) {
    let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
    let mut layout = AutoActionsLayout::default();
    let mut changed = None;
    ui.add_space(crate::ui_ext::SPACE_XS);
    ui.horizontal_wrapped(|ui| {
        Icon::Settings.ui(ui, 18.0, colors.accent);
        layout.header = ui
            .label(
                egui::RichText::new("Matched Auto-Actions")
                    .size(crate::ui_ext::SUBHEADING_FONT_SIZE)
                    .color(colors.text_primary)
                    .strong(),
            )
            .rect;
        layout.subtitle = ui
            .label(
                egui::RichText::new("Actions trigger automatically on clipboard match")
                    .small()
                    .color(colors.text_muted),
            )
            .rect;
    });
    ui.add_space(crate::ui_ext::SPACE_SM);

    egui::ScrollArea::vertical().show(ui, |ui| {
        let card_bg = colors.panel;
        let card = egui::Frame::NONE
            .fill(card_bg)
            .stroke(egui::Stroke::new(1.0_f32, colors.border_subtle))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(16, 14))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let mut trim = config.auto_actions.trim_link_tracking;
                    let title_color = contrast_text_c32(
                        card_bg,
                        Some(colors.text_primary),
                        palette,
                    );
                    let cb = ui.checkbox(
                        &mut trim,
                        egui::RichText::new("Clean Tracking from Links")
                            .strong()
                            .size(BODY_FONT_SIZE)
                            .color(title_color),
                    );
                    layout.checkbox = cb.rect;
                    if cb.changed() {
                        config.auto_actions.trim_link_tracking = trim;
                        changed = Some(trim);
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let status_text = if trim { "ENABLED" } else { "DISABLED" };
                        layout.status = ui
                            .scope(|ui| {
                                ui_ext::badge_pill(
                                    ui,
                                    status_text,
                                    trim.then_some(colors.success),
                                    palette,
                                );
                            })
                            .response
                            .rect;
                    });
                });

                ui.add_space(crate::ui_ext::ITEM_SPACING_Y);
                layout.explanation = ui
                    .label(
                        egui::RichText::new(
                            "Automatically strips tracking queries (utm_source, utm_medium, fbclid, gclid, twclid, si, etc.) when any HTTP or HTTPS URL is copied to the clipboard.",
                        )
                        .color(colors.text_primary),
                    )
                    .rect;
                ui.add_space(crate::ui_ext::SPACE_XS);
                layout.behavior = ui
                    .label(
                        egui::RichText::new(
                            "The active hand gets the cleaned link. Press Z to restore the original.",
                        )
                        .small()
                        .color(colors.text_muted),
                    )
                    .rect;
            });
        layout.card = card.response.rect;
        ui.add_space(14.0);
    });
    (changed, layout)
}

fn audio_strip_space_pressed(ctx: &egui::Context, audio_region_active: bool) -> bool {
    audio_region_active
        && !ctx.egui_wants_keyboard_input()
        && ctx.input(|i| i.key_pressed(egui::Key::Space))
}

fn recipe_needs_prompt(recipe: &Recipe, state: &SlotManager) -> Option<(String, String)> {
    for node in &recipe.graph.nodes {
        if let NodeKind::PromptOrHandText = node.kind {
            let hand_prop = node
                .props
                .get("hand")
                .map(|s| s.as_str())
                .unwrap_or("right");
            let item = if hand_prop.eq_ignore_ascii_case("left") {
                state.left_hand()
            } else {
                state.right_hand()
            };
            let has_text = item.is_some_and(|it| match &it.payload {
                little_clip_core::ClipPayload::Text(t)
                | little_clip_core::ClipPayload::Markdown(t) => !t.trim().is_empty(),
                little_clip_core::ClipPayload::Url(_) => true,
                _ => false,
            });
            if !has_text {
                let msg = node
                    .props
                    .get("prompt_message")
                    .cloned()
                    .unwrap_or_else(|| format!("Enter text for {}:", recipe.name));
                let def = node.props.get("default_text").cloned().unwrap_or_default();
                return Some((msg, def));
            }
        }
    }
    None
}

impl Drop for WorkbenchApp {
    fn drop(&mut self) {
        self.cancel_preview_loads();
    }
}

pub(crate) use clip_studios::{send_ipc_request, send_ipc_request_with_timeout};

struct PromptApp {
    title: String,
    message: String,
    input_text: String,
    recipe_name: Option<String>,
    first_frame: bool,
    palette: AppPalette,
    pending: Option<DaemonMutation>,
    error: Option<String>,
}

impl PromptApp {
    pub fn new(
        title: String,
        message: String,
        default_text: String,
        recipe_name: Option<String>,
        palette: AppPalette,
    ) -> Self {
        Self {
            title,
            message,
            input_text: default_text,
            recipe_name,
            first_frame: true,
            palette,
            pending: None,
            error: None,
        }
    }
}

impl PromptApp {
    fn poll_pending(&mut self, ctx: &egui::Context) -> bool {
        if let Some(job) = &self.pending
            && let Some(response) = job.poll(ctx)
        {
            self.pending = None;
            match workbench::action_result(response) {
                Ok(()) => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return true;
                }
                Err(error) => self.error = Some(error),
            }
        }
        false
    }
}

impl eframe::App for PromptApp {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &root.ctx().clone();
        if self.poll_pending(ctx) {
            return;
        }
        if self.pending.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        let colors = ui_appearance::WorkbenchColors::from_palette(&self.palette);
        let p_bg = colors.recessed;
        let p_border = colors.border_subtle;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(p_bg)
                    .stroke(egui::Stroke::new(1.0_f32, p_border))
                    .inner_margin(egui::Margin::symmetric(24, 20)),
            )
            .show(root, |ui| {
                let pending = self.pending.is_some();
                let pending_visible = crate::ui_ext::debounced_busy(
                    ctx,
                    egui::Id::unique("wb_prompt_pending_busy"),
                    pending,
                    crate::ui_ext::LOADING_SHOW_DELAY_SECS,
                );
                if pending {
                    ui.disable();
                }
                ui.horizontal(|ui| {
                    Icon::Sparkles.ui(ui, 18.0, colors.accent);
                    ui.heading(
                        egui::RichText::new(&self.title)
                            .color(colors.text_primary)
                            .strong(),
                    );
                });

                ui.add_space(crate::ui_ext::SPACE_SM);
                ui.label(
                    egui::RichText::new(&self.message)
                        .color(hex_to_c32(&self.palette.colors.text_secondary)),
                );

                ui.add_space(crate::ui_ext::SPACE_MD);
                let edit_resp = ui.add_sized(
                    [ui.available_width(), ui_ext::CONTROL_HEIGHT],
                    egui::TextEdit::singleline(&mut self.input_text)
                        .font(egui::TextStyle::Body)
                        .hint_text("Enter input text…"),
                );

                if self.first_frame {
                    edit_resp.request_focus();
                    self.first_frame = false;
                }

                let status_h = ui
                    .text_style_height(&egui::TextStyle::Body)
                    .max(crate::ui_ext::COMPACT_CONTROL_HEIGHT);
                let status_size = egui::vec2(ui.available_width(), status_h);
                ui.allocate_ui_with_layout(
                    status_size,
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_size(status_size);
                        ui.set_max_height(status_h);
                        ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
                        if pending_visible {
                            ui.add(egui::Spinner::new().size(crate::ui_ext::CONTROL_ICON_SIZE));
                            ui.label("Finishing the current action…");
                        } else if let Some(error) = &self.error {
                            Icon::Alert.ui(
                                ui,
                                crate::ui_ext::CONTROL_ICON_SIZE,
                                hex_to_c32(&self.palette.diff_del),
                            );
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(error)
                                        .color(hex_to_c32(&self.palette.diff_del)),
                                )
                                .truncate(),
                            )
                            .on_hover_text(error);
                        }
                    },
                );

                let enter =
                    edit_resp.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter));

                ui.add_space(crate::ui_ext::SPACE_XS);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let submit_btn = ui.add(
                            clip_ui::buttons::ButtonRole::Primary
                                .button("Run [Enter]", &self.palette),
                        );
                        let cancel_btn = ui.add(
                            clip_ui::buttons::ButtonRole::Secondary
                                .button("Cancel [Esc]", &self.palette),
                        );

                        if self.pending.is_none() && (submit_btn.clicked() || enter) {
                            let text = self.input_text.clone();
                            let request = if let Some(ref name) = self.recipe_name {
                                IpcRequest::ExecuteRecipeWithPrompt {
                                    recipe_name: name.clone(),
                                    prompt_text: Some(text),
                                }
                            } else {
                                IpcRequest::ExecuteLastAction {
                                    prompt_text: Some(text),
                                }
                            };
                            self.error = None;
                            self.pending =
                                Some(DaemonMutation::submit(request, DaemonMutationKind::Action));
                            ctx.request_repaint();
                        }

                        if self.pending.is_none() && cancel_btn.clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                });
            });
    }
}

fn run_prompt_modal(
    title: String,
    message: String,
    default_text: String,
    recipe_name: Option<String>,
) -> Result<(), eframe::Error> {
    let config = AppConfig::load();
    let palette = ui_appearance::palette(config.workbench.appearance);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([560.0, 240.0])
            .with_min_inner_size([360.0, 180.0])
            .with_resizable(true)
            .with_decorations(true)
            .with_app_id("little-clip-prompt")
            .with_window_type(egui::viewport::X11WindowType::Dialog)
            .with_title(format!("Little Screen Clip — {}", title)),
        persist_window: false,
        ..Default::default()
    };

    eframe::run_native(
        "clip-prompt",
        options,
        Box::new(move |cc| {
            ui_ext::configure_workbench_style(&cc.egui_ctx);
            ui_appearance::apply_visuals(&cc.egui_ctx, &palette);
            Ok(Box::new(PromptApp::new(
                title,
                message,
                default_text,
                recipe_name,
                palette,
            )))
        }),
    )
}

fn workbench_viewport(session: little_clip_core::SessionKind) -> egui::ViewportBuilder {
    let wayland = session == little_clip_core::SessionKind::Wayland;
    let viewport = egui::ViewportBuilder::default()
        .with_min_inner_size([640.0, 400.0])
        .with_resizable(true)
        .with_decorations(false)
        .with_transparent(wayland)
        .with_app_id("little-clip-workbench")
        .with_window_type(egui::viewport::X11WindowType::Dialog)
        .with_title("Little Screen Clip — Crafting Workbench");

    // egui-winit reapplies an explicit inner size after the first Wayland
    // configure, overriding the size chosen by the compositor's window rules.
    if wayland {
        viewport
    } else {
        viewport.with_inner_size([960.0, 540.0])
    }
}

fn install_vectors(cc: &eframe::CreationContext<'_>) -> Option<clip_ui::vectors::Runtime> {
    cc.gl
        .as_ref()
        .zip(cc.get_proc_address.as_deref())
        .and_then(|(gl, loader)| {
            // SAFETY: eframe invokes its creator with this window's context
            // current. Its matching loader is used only here, and on_exit
            // releases the UI-thread runtime before eframe destroys the context.
            unsafe { clip_ui::vectors::Runtime::install(&cc.egui_ctx, gl, loader) }
                .map_err(|error| tracing::warn!(%error, "Native vector initialization failed"))
                .ok()
        })
}

fn release_vectors(
    runtime: &mut Option<clip_ui::vectors::Runtime>,
    gl: Option<&eframe::glow::Context>,
) {
    if let (Some(runtime), Some(gl)) = (runtime, gl) {
        // SAFETY: eframe retains this application's current context through
        // on_exit. Runtime checks the identity before releasing GPU objects.
        if let Err(error) = unsafe { runtime.destroy(gl) } {
            tracing::error!(%error, "Native vector cleanup failed");
        }
    }
}

#[derive(Default)]
struct StartupFiles {
    audio: Option<PathBuf>,
    image: Option<PathBuf>,
    pdf: Option<PathBuf>,
    midi: Option<PathBuf>,
    scene: Option<PathBuf>,
    sheet: Option<PathBuf>,
    text: Option<PathBuf>,
    timeline: Option<StartupFileLoad>,
}

impl StartupFiles {
    fn parse(args: &[std::ffi::OsString]) -> Self {
        let path = |flags: &[&str]| {
            args.windows(2)
                .find(|pair| pair[0].to_str().is_some_and(|arg| flags.contains(&arg)))
                .map(|pair| PathBuf::from(&pair[1]))
        };
        let timeline = args.iter().position(|a| a == "--timeline").map(|at| {
            StartupFileLoad::Timeline(
                args.get(at + 1)
                    .filter(|s| !s.as_encoded_bytes().starts_with(b"-"))
                    .map(PathBuf::from),
            )
        });
        Self {
            audio: path(&["--audio", "-a"]),
            image: path(&["--image", "-i"]),
            pdf: path(&["--pdf"]),
            midi: path(&["--midi"]),
            scene: path(&["--scene"]),
            sheet: path(&["--sheet", "--spreadsheet"]),
            text: path(&["--text", "-t"]),
            timeline,
        }
    }
}

pub fn run_workbench() -> Result<(), eframe::Error> {
    if worker_cli::run() {
        return Ok(());
    }
    let raw: Vec<_> = std::env::args_os().collect();
    let args: Vec<_> = raw
        .iter()
        .map(|v| v.to_string_lossy().into_owned())
        .collect();
    match args.get(1).map(String::as_str) {
        #[cfg(feature = "docs")]
        Some("--internal-doc-screen") => {
            return tools::standalone::example(&args[2..])
                .map_err(|error| eframe::Error::AppCreation(error.to_string().into()));
        }
        Some("--tool") => return tools::standalone::run(&args[2..]),
        Some("--list-tools") => {
            tools::standalone::list();
            return Ok(());
        }
        _ => {}
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("Little Screen Clip — Crafting Workbench");
        println!("\nUsage: clip-workbench [OPTIONS]");
        println!("\nOptions:");
        println!("      --list-tools     List standalone tool IDs");
        println!("      --tool <ID>      Open a resizable tool window");
        println!("                       Add --separate-previews for optical-bench");
        println!("  -d, --diff           Open diff comparison viewer directly");
        println!("  -b, --binary         Open interactive binary diff viewer directly");
        println!("  -a, --audio <PATH>   Open audio waveform preview & slicer directly");
        println!("  -i, --image <PATH>   Open image preview & editor directly");
        println!("      --pdf <PATH>     Open PDF page editor directly");
        println!("      --midi <PATH>    Open MIDI piano roll directly");
        println!("      --timeline [PATH]  Arrange a new, Audacity or .lscdaw project");
        println!("      --scene <PATH>   Open a read-only 3D scene viewer directly");
        println!("      --sheet <PATH>   Open spreadsheet viewer directly");
        println!("  -t, --text <PATH>    Open text preview directly");
        println!("      --component-gallery  Open the UI component styling page directly");
        println!("      --nodes          Open Node Flows directly");
        println!("      --auto-actions   Open the Auto-Actions view directly");
        println!("  -l, --last           Re-execute last action (with modal prompt if needed)");
        println!("  -h, --help           Print help");
        return Ok(());
    }

    let is_last = args.iter().any(|a| a == "--last" || a == "-l");
    let is_diff = args.iter().any(|a| a == "--diff" || a == "-d");
    let is_binary_diff = args
        .iter()
        .any(|a| a == "--binary-diff" || a == "--binary" || a == "-b");
    let files = StartupFiles::parse(&raw);
    let open_component_gallery = args.iter().any(|a| a == "--component-gallery");
    let start_node_machine = args.iter().any(|a| a == "--nodes" || a == "--node-machine");
    let start_auto_actions = args
        .iter()
        .any(|a| a == "--auto-actions" || a == "--actions");

    if is_last {
        let state = match send_ipc_request(&IpcRequest::GetState) {
            Ok(IpcResponse::State(s)) => *s,
            _ => SlotManager::default(),
        };

        if let Ok(IpcResponse::LastAction(Some(action))) =
            send_ipc_request(&IpcRequest::GetLastAction)
        {
            match action {
                little_clip_core::ipc::LastAction::Recipe { recipe_name } => {
                    if let Some(recipe) = find_recipe_by_name(&recipe_name)
                        && let Some((msg, def)) = recipe_needs_prompt(&recipe, &state)
                    {
                        return run_prompt_modal(recipe.name.clone(), msg, def, Some(recipe.name));
                    }
                    // No prompt needed, execute immediately
                    let _ = send_ipc_request(&IpcRequest::ExecuteLastAction { prompt_text: None });
                    return Ok(());
                }
                little_clip_core::ipc::LastAction::Op { .. } => {
                    let _ = send_ipc_request(&IpcRequest::ExecuteLastAction { prompt_text: None });
                    return Ok(());
                }
            }
        } else {
            eprintln!("No last action available to run.");
            return Ok(());
        }
    }

    let Some(_instance_lock) = popup::claim_instance() else {
        return Ok(());
    };

    let options = eframe::NativeOptions {
        viewport: workbench_viewport(little_clip_core::detect_session_kind()),
        depth_buffer: 24,
        persist_window: false,
        ..Default::default()
    };

    eframe::run_native(
        "clip-workbench",
        options,
        Box::new(move |cc| {
            ui_ext::configure_workbench_style(&cc.egui_ctx);
            let vector_runtime = install_vectors(cc);
            let mut app = WorkbenchApp::new(
                cc.egui_ctx.clone(),
                is_diff,
                is_binary_diff,
                files,
                open_component_gallery,
                start_node_machine,
                start_auto_actions,
            );
            app.tools.attach(cc);
            app.vector_runtime = vector_runtime;
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
#[path = "workbench/tests/mod.rs"]
mod workbench_layout_tests;
