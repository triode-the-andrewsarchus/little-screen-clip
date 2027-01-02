//! Lifecycle shared by the two desktop hosts. Hosts retain their navigation,
//! loading and close policy, and can match the concrete state for editing.
use crate::{
    audio_preview::AudioPreviewState, diff_view::DiffViewerState, image_preview::ImagePreviewState,
    midi_view::MidiViewerState, model3d_view::Model3dViewerState, pdf_view::PdfEditorState,
    splat_view::SplatViewerState, spreadsheet_view::SpreadsheetViewerState,
    text_editor::TextSession,
};
use egui::{Context, Ui};
use little_clip_core::palette::AppPalette;

pub enum StudioSession {
    Comparison(Box<DiffViewerState>),
    Audio(Box<AudioPreviewState>),
    Timeline(Box<crate::arrangement::Studio>),
    Image(Box<ImagePreviewState>),
    Sheet(SpreadsheetViewerState),
    Pdf(Box<PdfEditorState>),
    Midi(MidiViewerState),
    Model(Model3dViewerState),
    Scene(Box<SplatViewerState>),
    Text(Box<TextSession>),
}

impl StudioSession {
    pub fn tick(&mut self, ctx: &Context) {
        match self {
            Self::Comparison(state) => state.tick(ctx),
            Self::Audio(state) => state.tick(ctx),
            Self::Timeline(state) => state.tick(ctx),
            Self::Image(state) => state.tick(ctx),
            Self::Pdf(state) => state.tick(ctx),
            Self::Midi(state) => state.tick(ctx),
            Self::Model(state) => state.tick(ctx),
            Self::Scene(state) => state.tick(ctx),
            Self::Text(state) => state.tick(ctx),
            Self::Sheet(_) => {}
        }
    }

    pub fn render(&mut self, ui: &mut Ui, palette: &AppPalette, close: &mut bool) {
        let ctx = ui.ctx().clone();
        match self {
            Self::Comparison(state) => state.render_ui(ui, &ctx, palette, close),
            Self::Audio(state) => state.render_ui(ui, &ctx, palette, close),
            Self::Timeline(state) => state.render(ui, palette, close),
            Self::Image(state) => state.render_ui(ui, &ctx, palette, close),
            Self::Sheet(state) => state.render_ui(ui, &ctx, palette, close),
            Self::Pdf(state) => state.render_ui(ui, &ctx, palette, close),
            Self::Midi(state) => state.render_ui(ui, palette, close),
            Self::Model(state) => state.render_ui(ui, palette, close),
            Self::Scene(state) => state.render_ui(ui, palette, close),
            Self::Text(state) => state.ui(ui, palette, close),
        }
    }

    /// Includes timelines retained behind the basic audio and MIDI editors.
    pub fn timeline_dirty(&self) -> bool {
        match self {
            Self::Timeline(state) => state.has_unsaved_changes(),
            Self::Audio(state) => state.timeline_dirty(),
            Self::Midi(state) => state.timeline_dirty(),
            _ => false,
        }
    }

    /// Accepted work needs another tick before the host may drop this session.
    pub fn writes_pending(&self) -> bool {
        match self {
            Self::Comparison(state) => state.copy_pending(),
            Self::Image(state) => state.file_write_pending(),
            Self::Audio(state) => state.file_write_pending(),
            Self::Timeline(state) => state.writes_pending(),
            Self::Text(state) => state.busy(),
            Self::Pdf(state) => state.file_write_pending(),
            Self::Midi(state) => state.export_pending(),
            Self::Sheet(_) | Self::Model(_) | Self::Scene(_) => false,
        }
    }

    pub fn stop_playback(&mut self) {
        match self {
            Self::Audio(state) => state.stop(),
            Self::Timeline(state) => state.stop(),
            Self::Midi(state) => state.stop(),
            _ => {}
        }
    }
}
