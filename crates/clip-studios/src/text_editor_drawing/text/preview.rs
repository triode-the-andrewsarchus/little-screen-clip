//! Only the committed scene can publish source edits or accept gestures.
use super::*;
use crate::diagram_preview::{NativeFrame, Pixels, RENDER_BUDGET};
use little_clip_core::diagram::drawing::TextInfo;

pub(in crate::text_editor_drawing) struct LiveText {
    model: Arc<Scene>,
    original: Option<TextInfo>,
    draft: TextDraft,
    image: Preview,
}

impl LiveText {
    pub(in crate::text_editor_drawing) fn matches(&self, change: &Action) -> bool {
        matches!(change, Action::Text(draft) if draft == &self.draft)
            && self
                .image
                .frame(Format::Excalidraw)
                .is_some_and(|frame| frame.fresh)
    }

    fn new(model: &Arc<Scene>, draft: &TextDraft) -> Self {
        let original = match &draft.target {
            TextTarget::Existing(id) => model.text_info(id).ok().flatten(),
            TextTarget::New { .. } => None,
        };
        Self {
            model: model.clone(),
            original,
            draft: draft.clone(),
            image: Preview::default(),
        }
    }

    fn frame(
        &mut self,
        ctx: &egui::Context,
        draft: &TextDraft,
        changed: bool,
    ) -> Option<NativeFrame> {
        if changed {
            self.draft.clone_from(draft);
            if self.original.as_ref().is_some_and(|original| {
                draft.value == original.text
                    && draft.font == original.font
                    && draft.wrap == original.wrapped
            }) {
                // Simply selecting text or undoing input needs no worker.
                self.image = Preview::default();
                return None;
            }
        }
        self.image
            .draft_frame(ctx, Format::Excalidraw, changed, || {
                let model = self.model.clone();
                let edit = Action::Text(draft.clone());
                Task::start(BackgroundJobs::global(), RENDER_BUDGET, move |cancelled| {
                    let proposal = edit.apply(&model)?;
                    let source = proposal.as_deref().unwrap_or_else(|| model.source());
                    Pixels::render(Format::Excalidraw, source, None, cancelled)
                })
            })
    }
}

impl DrawingEditor {
    pub(in crate::text_editor_drawing) fn text_frame(
        &mut self,
        ctx: &egui::Context,
        ready: bool,
    ) -> Option<NativeFrame> {
        if !ready {
            // Queue keeps only a fully rendered, identical submission. Hold
            // those pixels until the committed source has its own artwork.
            return self.text_preview.as_ref()?.image.frame(Format::Excalidraw);
        }
        let Some((model, draft)) =
            self.model
                .as_ref()
                .zip(self.text_draft.as_ref())
                .filter(|(_, draft)| {
                    !self.busy()
                        && self.edit_error.is_none()
                        && !self.layers_open
                        && self.gesture.is_none()
                        && draft.within_limit()
                        && !draft.value.trim().is_empty()
                })
        else {
            self.text_preview = None;
            return None;
        };
        let new_target = self.text_preview.as_ref().is_none_or(|live| {
            !Arc::ptr_eq(&live.model, model) || live.draft.target.id() != draft.target.id()
        });
        if new_target {
            self.text_preview = Some(Box::new(LiveText::new(model, draft)));
        }
        let live = self.text_preview.as_mut()?;
        let frame = live.frame(ctx, draft, new_target || *draft != live.draft);
        if let Some(error) = live.image.error() {
            self.text_notice = Some(error.to_owned());
            return None;
        }
        frame
    }
}
