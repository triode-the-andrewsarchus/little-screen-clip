//! Text measurement is shared between temporary previews and accepted edits.
use super::*;
use little_clip_core::diagram::drawing::{TextContent, TextCreation, TextStyle};
mod preview;
pub(super) use preview::LiveText;
mod typography;
use typography::Submit;

#[derive(Clone, PartialEq)]
pub(super) enum TextTarget {
    Existing(String),
    New {
        id: String,
        at: [f64; 2],
        container: Option<String>,
        style: Box<Style>,
    },
}
impl TextTarget {
    fn id(&self) -> &str {
        match self {
            Self::Existing(id) | Self::New { id, .. } => id,
        }
    }
}
#[derive(Clone, PartialEq)]
pub(super) struct TextDraft {
    pub target: TextTarget,
    pub value: String,
    pub font: TextStyle,
    pub fit: bool,
    pub wrap: bool,
}
#[derive(Clone)]
pub(super) enum Action {
    Change(Box<Change>),
    Text(TextDraft),
}
impl From<Change> for Action {
    fn from(change: Change) -> Self {
        Self::Change(Box::new(change))
    }
}

impl Action {
    pub(super) fn apply(self, model: &Scene) -> Result<Option<String>, String> {
        model
            .apply(self.resolve(model)?)
            .map_err(|error| error.message)
    }

    pub(super) fn resolve(self, model: &Scene) -> Result<Change, String> {
        match self {
            Self::Change(change) => Ok(*change),
            Self::Text(draft) => draft.resolve(model),
        }
    }
}

impl TextDraft {
    fn within_limit(&self) -> bool {
        self.value.chars().nth(4096).is_none()
    }

    fn measure(&self, display: &str) -> Result<[f64; 2], String> {
        clip_diagrams::diagram::measure_drawing_text(
            display,
            self.font.family,
            self.font.size,
            self.font.line_height,
        )
    }
    fn layout(&mut self, model: &Scene) -> Result<(String, [f64; 2]), String> {
        let owner = match &self.target {
            TextTarget::Existing(id) => Some(id),
            TextTarget::New { container, .. } => container.as_ref(),
        };
        let display = if self.wrap {
            model
                .wrap_label(
                    owner.ok_or("Select a shape label to wrap.")?,
                    &self.value,
                    &self.font,
                    |runs| {
                        clip_diagrams::diagram::measure_drawing_runs(
                            runs,
                            self.font.family,
                            self.font.size,
                        )
                    },
                )
                .map_err(|e| e.message)?
        } else {
            self.value.clone()
        };
        let mut size = self.measure(&display)?;
        if self.fit {
            model
                .fit_label(
                    owner.ok_or("Select a shape label to fit.")?,
                    size,
                    &mut self.font,
                )
                .map_err(|e| e.message)?;
            size = self.measure(&display)?;
        }
        Ok((display, size))
    }
    fn resolve(mut self, model: &Scene) -> Result<Change, String> {
        let (display, size) = self.layout(model)?;
        let content = TextContent {
            original: self.value,
            display,
            width: excalidraw_number(size[0])?,
            height: excalidraw_number(size[1])?,
        };
        let font = self.font;
        match self.target {
            TextTarget::Existing(id) => Ok(Change::Typeset {
                id,
                content,
                font,
                center: self.fit,
            }),
            TextTarget::New {
                id,
                at,
                container,
                style,
            } => {
                let position = match &container {
                    Some(owner) => model
                        .label_position(owner, size, &font)
                        .map_err(|e| e.message)?,
                    None => at,
                };
                Ok(Change::CreateText(TextCreation {
                    id,
                    position,
                    content,
                    font,
                    style: *style,
                    container,
                }))
            }
        }
    }
}
fn excalidraw_number(value: f64) -> Result<little_clip_core::diagram::drawing::Number, String> {
    little_clip_core::diagram::drawing::Number::from_f64(value).map_err(|error| error.to_string())
}

impl DrawingEditor {
    pub(super) fn accept_edit(&mut self, edit: Action, scene: &Scene) {
        if let Action::Change(change) = &edit
            && matches!(
                change.as_ref(),
                Change::Layers {
                    action: LayerAction::Duplicate(_),
                    ..
                }
            )
            && let Some(old) = self.model.as_ref()
        {
            self.selected = scene
                .items
                .iter()
                .skip(old.items.len())
                .filter(|i| i.container.is_none())
                .map(|i| i.id.clone())
                .collect();
            self.reset_selection();
        }
        if let Action::Change(change) = &edit
            && matches!(change.as_ref(), Change::RemoveLabel { .. })
        {
            self.reset_selection();
        }
        if let Action::Change(change) = &edit
            && let Change::Resize { id, .. } = change.as_ref()
            && let Some(draft) = &mut self.text_draft
            && draft.target.id() == id
            && let Ok(Some(info)) = scene.text_info(id)
        {
            // Corner resizing also changes the standalone font. Keep typed
            // words but don't restore the stale size on the next Apply.
            draft.font.size = info.font.size;
        }
        self.accept_text(edit);
    }

    fn accept_text(&mut self, action: Action) {
        if let Action::Text(draft) = action
            && self.text_draft.as_ref() == Some(&draft)
        {
            self.selected = vec![draft.target.id().to_owned()];
            self.text_draft = None;
        }
    }

    pub(super) fn reject_text(&mut self, action: Action) {
        if let Action::Text(draft) = action
            && self.text_draft.is_none()
            && self.text_selection.as_deref() == Some(draft.target.id())
        {
            self.text_draft = Some(draft);
        }
    }

    pub(super) fn new_text(&mut self, at: [f64; 2], container: Option<String>) {
        self.layers_open = false;
        let id = uuid::Uuid::new_v4().to_string();
        self.text_selection = Some(id.clone());
        self.text_focus = true;
        let mut font = TextStyle::default();
        if container.is_some() {
            font.centered();
        }
        self.text_draft = Some(TextDraft {
            fit: false,
            wrap: container.is_some() && self.single().is_some_and(Item::is_shape),
            font,
            target: TextTarget::New {
                id,
                at,
                container,
                style: Box::new(self.style.clone()),
            },
            value: "Text".into(),
        });
    }

    pub(super) fn text_controls(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        self.text_notice = None;
        if self.tool.is_none()
            && self.selected.len() != 1
            && self
                .text_draft
                .as_ref()
                .is_some_and(|draft| matches!(draft.target, TextTarget::Existing(_)))
        {
            self.text_draft = None;
            self.text_selection = None;
        }
        if self.tool.is_none()
            && !self.busy()
            && self.text_draft.is_none()
            && self.selected.len() == 1
            && let (Some(model), Some(id)) = (&self.model, self.selected.first())
        {
            match model.text_info(id) {
                Ok(Some(info)) if self.text_selection.as_deref() != Some(info.id.as_str()) => {
                    self.text_selection = Some(info.id.clone());
                    self.text_draft = Some(TextDraft {
                        target: TextTarget::Existing(info.id),
                        value: info.text,
                        font: info.font,
                        fit: false,
                        wrap: info.wrapped,
                    });
                }
                Err(error) => {
                    self.text_notice = Some(error.message);
                }
                _ => {}
            }
        }
        let Some(mut draft) = self.text_draft.take() else {
            self.text_focus = false;
            return;
        };
        let owner = self.single();
        let bound = owner.is_some_and(|i| i.is_shape());
        let arrow = owner.is_some_and(|i| i.kind == Kind::Arrow);
        let rejected = self.edit_error.as_ref().map(|_| draft.clone());
        let submit = ui
            .add_enabled_ui(!self.busy(), |ui| {
                draft.controls(ui, palette, &mut self.text_focus, bound, arrow)
            })
            .inner;
        if let TextTarget::New {
            style,
            container: None,
            ..
        } = &mut draft.target
        {
            style.as_mut().clone_from(&self.style);
        }
        if rejected.is_some_and(|previous| previous != draft) {
            self.edit_error = None;
            draft.fit = false;
        }
        match submit {
            Submit::Commit { fit } => {
                draft.fit = fit;
                self.queue(Action::Text(draft.clone()));
                self.tool = None;
                self.text_draft = Some(draft);
            }
            Submit::Remove => {
                self.queue(Change::RemoveLabel {
                    id: draft.target.id().to_string(),
                });
                self.text_draft = Some(draft);
            }
            Submit::Cancel => {
                self.tool = None;
                self.edit_error = None;
            }
            Submit::Idle => self.text_draft = Some(draft),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = include_str!("../../../../docs/examples/diagrams/drawing.excalidraw");

    fn draft(value: &str) -> TextDraft {
        TextDraft {
            target: TextTarget::Existing("capture-label".into()),
            value: value.into(),
            font: TextStyle::default(),
            fit: false,
            wrap: false,
        }
    }

    fn editor(draft: &TextDraft) -> DrawingEditor {
        DrawingEditor {
            source: Some(Arc::from(SOURCE)),
            model: Some(Arc::new(Scene::parse(SOURCE).unwrap())),
            selected: vec![draft.target.id().into()],
            text_selection: Some(draft.target.id().into()),
            text_draft: Some(draft.clone()),
            ..Default::default()
        }
    }

    fn assert_unchanged(editor: &DrawingEditor) {
        assert!(!editor.busy());
        assert_eq!(editor.source.as_deref(), Some(SOURCE));
        assert_eq!(editor.model.as_ref().unwrap().source(), SOURCE);
    }

    fn text_frame(editor: &mut DrawingEditor, ctx: &egui::Context, input: egui::RawInput) {
        let _ = clip_ui::test_support::run_frame(ctx, input, |context| {
            context.root_ui(|ui| {
                egui::CentralPanel::default()
                    .show(ui, |ui| editor.text_controls(ui, &AppPalette::default()))
            });
        });
    }

    fn complete(editor: &mut DrawingEditor) -> Option<Poll> {
        let context = egui::Context::default();
        let deadline = Instant::now() + Duration::from_secs(2);
        while editor.busy() {
            let result = editor.poll(&context, SOURCE);
            if result.is_some() {
                return result;
            }
            assert!(
                Instant::now() < deadline,
                "accepted drawing edit did not settle"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    #[test]
    fn draft_artwork_tracks_the_latest_typing_without_publishing_an_edit() {
        let ctx = egui::Context::default();
        let mut editor = editor(&draft("Review"));
        let frame = |editor: &mut DrawingEditor| {
            let deadline = Instant::now() + Duration::from_secs(4);
            loop {
                if let Some(frame) = editor.text_frame(&ctx, true)
                    && frame.fresh
                {
                    return frame.texture;
                }
                assert!(Instant::now() < deadline, "{:?}", editor.text_notice);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let first = frame(&mut editor);
        editor.text_draft = Some(draft("Bad\0draft"));
        assert!(!editor.text_frame(&ctx, true).unwrap().fresh);
        editor.text_draft = Some(draft("Ready"));
        let last = frame(&mut editor);
        assert_ne!(last, first);
        assert!(editor.text_notice.is_none());
        assert_unchanged(&editor);
        let live = editor.text_preview.as_ref().unwrap();
        assert!(!live.matches(&Action::Text(draft("Review"))));
        editor.queue(Action::Text(draft("Ready")));
        assert_eq!(editor.text_frame(&ctx, false).unwrap().texture, last);
        assert!(matches!(complete(&mut editor), Some(Poll::Changed(_))));
        assert_eq!(editor.text_frame(&ctx, false).unwrap().texture, last);
        assert!(editor.text_frame(&ctx, true).is_none());
        assert!(editor.text_preview.is_none());
    }

    #[test]
    fn suspending_replacing_or_accepting_a_draft_retires_its_preview() {
        let ctx = egui::Context::default();
        let mut editor = editor(&draft("Review"));
        editor.text_frame(&ctx, true);
        assert!(editor.text_preview.is_some());
        editor.suspend();
        assert!(editor.text_preview.is_none());
        editor.text_draft = None;
        assert!(editor.text_frame(&ctx, true).is_none());
        assert_unchanged(&editor);
        editor.text_draft = Some(draft("Review"));
        editor.text_frame(&ctx, true);
        editor.queue(Action::Text(draft("Review")));
        assert!(editor.text_preview.is_none());
        assert!(editor.text_frame(&ctx, true).is_none());
        assert!(matches!(complete(&mut editor), Some(Poll::Changed(_))));
        editor.new_text([0., 0.], None);
        editor.text_frame(&ctx, true);
        assert!(editor.text_preview.is_some());
        editor.poll(&ctx, SOURCE);
        assert!(editor.text_draft.is_none() && editor.text_preview.is_none());
    }

    #[test]
    fn failed_validation_and_measurement_retain_exact_submitted_text() {
        for value in [
            "This label is much too wide for its rectangular container",
            "bad\0text",
        ] {
            let submitted = draft(value);
            let mut editor = editor(&submitted);
            editor.queue(Action::Text(submitted.clone()));
            assert!(matches!(complete(&mut editor), Some(Poll::Failed)));
            assert!(editor.text_draft.as_ref() == Some(&submitted));
            assert!(editor.edit_error.is_some());
            assert_unchanged(&editor);
        }
    }

    #[test]
    fn correcting_rejected_text_clears_its_error_before_the_next_apply() {
        let ctx = egui::Context::default();
        let submitted = draft("This text is much too wide for this shape");
        let mut editor = editor(&submitted);
        editor.queue(Action::Text(submitted));
        assert!(matches!(complete(&mut editor), Some(Poll::Failed)));
        editor.text_focus = true;
        text_frame(&mut editor, &ctx, Default::default());
        assert!(editor.failed());
        text_frame(
            &mut editor,
            &ctx,
            egui::RawInput {
                events: vec![egui::Event::Text("Ready".into())],
                ..Default::default()
            },
        );
        assert_eq!(editor.text_draft.as_ref().unwrap().value, "Ready");
        assert!(!editor.failed());
        assert_unchanged(&editor);
    }

    #[test]
    fn timeout_recovers_dismissed_text_but_never_replaces_a_newer_draft() {
        let submitted = draft("Retain this exact replacement\nwith two lines");
        for newer in [None, Some(draft("A newer unsubmitted replacement"))] {
            let mut editor = editor(&submitted);
            editor.queued = Some(PendingEdit {
                change: Action::Text(submitted.clone()),
                started: Instant::now() - Duration::from_secs(4),
            });
            editor.text_draft = newer.clone();
            assert!(matches!(
                editor.poll(&egui::Context::default(), SOURCE),
                Some(Poll::Failed)
            ));
            assert!(editor.text_draft.as_ref() == Some(newer.as_ref().unwrap_or(&submitted)));
            assert_unchanged(&editor);
        }
    }

    #[test]
    fn failed_text_does_not_reopen_over_a_newer_selection_or_source_revision() {
        let submitted = draft("Submitted replacement");
        let mut editor = editor(&submitted);
        editor.queued = Some(PendingEdit {
            change: Action::Text(submitted),
            started: Instant::now(),
        });
        editor.text_draft = None;
        editor.text_selection = Some("a-newer-dismissed-draft".into());
        assert!(matches!(
            editor.task_error("validation failed".into()),
            Some(Poll::Failed)
        ));
        assert!(editor.text_draft.is_none());

        let submitted = draft("Must not reach a different source");
        let mut editor = self::editor(&submitted);
        editor.queued = Some(PendingEdit {
            change: Action::Text(submitted),
            started: Instant::now() - Duration::from_secs(4),
        });
        assert!(matches!(
            editor.poll(&egui::Context::default(), "a newer source"),
            Some(Poll::Replaced)
        ));
        assert!(editor.text_draft.is_none());
        assert!(editor.queued.is_none());
        assert!(editor.pending.is_none());
    }

    #[test]
    fn successful_no_op_closes_only_its_matching_draft_without_source_changes() {
        for newer in [None, Some(draft("Keep this newer input"))] {
            let submitted = draft("Capture");
            let mut editor = editor(&submitted);
            editor.queue(Action::Text(submitted));
            if let Some(newer) = &newer {
                editor.text_draft = Some(newer.clone());
            }
            assert!(complete(&mut editor).is_none());
            assert!(editor.text_draft.as_ref() == newer.as_ref());
            assert!(editor.edit_error.is_none());
            assert_unchanged(&editor);
        }
    }

    #[test]
    fn form_refresh_cannot_replace_a_newer_draft_with_selected_source_text() {
        let mut editor = editor(&draft("Submitted"));
        let newer = TextDraft {
            target: TextTarget::Existing("caption".into()),
            ..draft("Newer exact input\nfor a different target")
        };
        editor.text_selection = Some("caption".into());
        editor.text_draft = Some(newer.clone());
        let context = egui::Context::default();
        text_frame(&mut editor, &context, Default::default());
        assert!(editor.text_draft.as_ref() == Some(&newer));
    }

    #[test]
    fn ctrl_enter_releases_the_label_field_for_drawing_undo() {
        let mut editor = editor(&draft("Review"));
        editor.selected = vec!["capture".into()];
        let model = editor.model.clone().unwrap();
        let ctx = egui::Context::default();
        editor.double_click(&model);
        text_frame(&mut editor, &ctx, Default::default());
        let field = ctx.memory(|m| m.focused()).unwrap();
        assert!(egui::TextEdit::load_state(&ctx, field).is_some());
        text_frame(
            &mut editor,
            &ctx,
            clip_ui::test_support::key(egui::Key::Enter, egui::Modifiers::COMMAND),
        );
        assert!(!ctx.memory(|m| m.has_focus(field)));
        assert!(matches!(complete(&mut editor), Some(Poll::Changed(_))));
        text_frame(&mut editor, &ctx, Default::default());
        assert!(editor.text_draft.is_none());
    }

    #[test]
    fn text_requests_measure_inside_the_existing_edit_job_and_keep_the_shared_model_owner() {
        let source = include_str!("../../../../docs/examples/diagrams/drawing.excalidraw");
        let model = Scene::parse(source).unwrap();
        let action = Action::Text(draft("Label"));
        let change = action.resolve(&model).unwrap();
        let Change::Typeset {
            ref id,
            ref content,
            ..
        } = change
        else {
            panic!("expected text edit");
        };
        assert_eq!(id, "capture-label");
        let expected =
            clip_diagrams::diagram::measure_drawing_text("Label", 5, 24.0, 1.25).unwrap();
        assert_eq!(content.width.as_f64().unwrap(), expected[0]);
        assert!(model.apply(change).unwrap().is_some());
        assert_eq!(model.source(), source);
    }

    #[test]
    fn wrapped_fit_keeps_the_authored_input_and_measures_what_is_rendered() {
        let model = Scene::parse(SOURCE).unwrap();
        let mut submitted = draft("Review comments");
        submitted.wrap = true;
        submitted.fit = true;
        let change = submitted.resolve(&model).unwrap();
        let result = model.apply(change).unwrap().unwrap();
        let data: serde_json::Value = serde_json::from_str(&result).unwrap();
        let label = &data["elements"][3];
        assert_eq!(label["text"], "Review\ncomments");
        assert_eq!(label["originalText"], "Review comments");
        assert_eq!(label["fontSize"], 24.);
        let size =
            clip_diagrams::diagram::measure_drawing_text("Review\ncomments", 5, 24., 1.25).unwrap();
        let scene = Scene::parse(&result).unwrap();
        let info = scene.text_info("capture").unwrap().unwrap();
        assert!(info.wrapped);
        assert_eq!(info.text, "Review comments");
        let b = scene.items[3].bounds;
        assert_eq!([b.width, b.height], size);
        assert_eq!(b.center(), scene.items[0].bounds.center());
    }

    #[test]
    fn fit_remeasures_before_committing_a_single_centered_revision() {
        let mut submitted = draft("Send a replacement label across the connection");
        submitted.fit = true;
        submitted.font.size = 48.;
        submitted.font.family = 6;
        submitted.font.line_height = 1.35;
        let mut editor = editor(&submitted);
        editor.queue(Action::Text(submitted.clone()));
        let Some(Poll::Changed(source)) = complete(&mut editor) else {
            panic!("{:?}", editor.edit_error)
        };
        let model = Scene::parse(&source).unwrap();
        let info = model.text_info("capture").unwrap().unwrap();
        assert_eq!(info.text, submitted.value);
        assert_eq!(info.font.family, 6);
        assert!(info.font.size < 48.);
        let size =
            clip_diagrams::diagram::measure_drawing_text(&info.text, 6, info.font.size, 1.35)
                .unwrap();
        let bounds = model.items.iter().find(|i| i.id == info.id).unwrap().bounds;
        assert_eq!([bounds.width, bounds.height], size);
        assert_eq!(bounds.center(), model.items[0].bounds.center());
        assert!(editor.text_draft.is_none());
    }
}
