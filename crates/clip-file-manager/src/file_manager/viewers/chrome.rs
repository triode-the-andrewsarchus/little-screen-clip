//! Files owns navigation and naming; studios keep their editing and playback state.
use super::*;
use crate::shell::file_editor::FileEditor;
use clip_ui::buttons::ButtonRole;

impl Viewers {
    // Naming and navigation share the same accepted-write/dialog exclusion.
    fn file_controls_ready(&mut self) -> bool {
        !self.confirm_close
            && !self.collection_pending()
            && !self.collection_modal()
            && !self.rename.open
            && !self.rename.busy()
            && !self.writes_pending()
    }
    pub(in crate::file_manager) fn menu_controls(&mut self, ui: &mut Ui, palette: &AppPalette) {
        let ready = self.file_controls_ready() && !self.audio_return_saving;
        // The menu is laid out from the right edge inward.
        if let (Some(collection), Some(ViewerSession::Shared(Studio::Image(active)))) =
            (&mut self.gallery, &self.session)
        {
            collection.export_controls(ui, Some(active), ready && self.loading.is_none(), palette);
        }
        if ui
            .add_enabled(
                ready,
                ButtonRole::Secondary.button("Back to folder", palette),
            )
            .on_hover_text("Return to the folder [Esc]")
            .clicked()
        {
            self.close_requested = true;
        }
    }
    pub(in crate::file_manager) fn take_file_renames(&mut self) -> Vec<(PathBuf, PathBuf)> {
        std::mem::take(&mut self.renamed)
    }
    pub(super) fn writes_pending(&self) -> bool {
        match &self.session {
            Some(ViewerSession::Shared(state)) => state.writes_pending(),
            Some(ViewerSession::Geography(state)) => state.writes_pending(),
            Some(ViewerSession::VcvPatch(state)) => state.panel_job_pending(),
            Some(ViewerSession::Signals(state)) => state.session_write_pending(),
            Some(ViewerSession::Tags(state)) => state.writes_pending(),
            _ => false,
        }
    }
    pub(super) fn session_busy(&self) -> bool {
        self.writes_pending()
            || match &self.session {
                Some(ViewerSession::Shared(Studio::Audio(state))) => state.is_loading_analysis,
                Some(ViewerSession::Shared(Studio::Model(state))) => state.rx.is_some(),
                Some(ViewerSession::Shared(Studio::Scene(state))) => state.file_load_pending(),
                _ => false,
            }
    }
    pub(super) fn session_dirty(&self) -> bool {
        match &self.session {
            Some(ViewerSession::Shared(Studio::Image(state))) => state.has_unsaved_changes(),
            Some(ViewerSession::Shared(Studio::Audio(state))) => {
                self.pad_audio || state.has_session_edits()
            }
            Some(ViewerSession::Shared(Studio::Timeline(state))) => state.has_unsaved_changes(),
            Some(ViewerSession::Shared(Studio::Midi(state))) => state.timeline_dirty(),
            Some(ViewerSession::Shared(Studio::Text(state))) => state.dirty(),
            Some(ViewerSession::Signals(state)) => state.session_dirty(),
            Some(ViewerSession::Tags(state)) => state.dirty(),
            _ => false,
        }
    }
    fn editor_source(&self) -> Option<FileSource> {
        match &self.session {
            Some(ViewerSession::Archive(state)) => Some(state.file_source()),
            Some(ViewerSession::Shared(Studio::Image(state))) => state.file_source(),
            Some(ViewerSession::Shared(Studio::Audio(state))) => state.file_source(),
            Some(ViewerSession::Shared(Studio::Timeline(state))) => state.source(),
            Some(ViewerSession::Shared(Studio::Text(state))) => state.file_source(),
            Some(ViewerSession::Video(state)) => Some(state.file_source()),
            _ => None,
        }
    }
    pub(super) fn poll_file_source(&mut self, ctx: &Context) {
        if let Some((path, receiver)) = &self.source_request {
            match receiver.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(40));
                    return;
                }
                result => {
                    if self.path.as_ref() == Some(path) {
                        match result
                            .map_err(|e| e.to_string())
                            .and_then(|r| r.map_err(|e| e.to_string()))
                            .and_then(|r| r)
                        {
                            Ok(source) => {
                                self.source = Some(source);
                                self.source_path = Some(path.clone());
                            }
                            Err(error) => {
                                self.error = Some(format!("File identity unavailable: {error}"))
                            }
                        }
                    }
                    self.source_request = None;
                }
            }
        }
        if self.editor_source().is_some()
            || self.office_preview
            || matches!(self.session, Some(ViewerSession::System(_)))
        {
            return;
        }
        let Some(path) = self.path.as_ref() else {
            return;
        };
        if self
            .source_path
            .as_ref()
            .is_some_and(|source_path| source_path != path)
        {
            let target = path.clone();
            self.source = None;
            let (_, receiver) = BackgroundJobs::global()
                .submit(Duration::from_secs(30), move || {
                    FileSource::capture(&target)
                });
            self.source_request = Some((path.clone(), receiver));
            ctx.request_repaint_after(Duration::from_millis(40));
        }
    }
    pub(super) fn render_file_session(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        close: &mut bool,
        copies: &mut super::super::preview_copy::Copies,
    ) {
        if matches!(
            self.session,
            Some(ViewerSession::Shared(Studio::Comparison(_)))
        ) {
            self.render_session(ui, palette, close, copies);
            return;
        }
        let source = self.editor_source().or_else(|| self.source.clone());
        let archive_label = self.archive_location.as_ref().and_then(|(root, label)| {
            self.path
                .as_ref()?
                .strip_prefix(root)
                .ok()
                .map(|suffix| label.join(suffix))
        });
        let can_rename = self.session.as_mut().and_then(rename_target).is_some()
            && self.file_controls_ready()
            && archive_label.is_none()
            && source.is_some()
            && !self.session_busy();
        let chrome = FileEditor {
            path: archive_label
                .clone()
                .or_else(|| self.path.clone())
                .unwrap_or_default(),
            rename_enabled: can_rename,
            rename_clicked: false,
            suspend_keyboard: !ui.is_enabled(),
            photo: self
                .gallery
                .as_ref()
                .filter(|_| matches!(self.session, Some(ViewerSession::Shared(Studio::Image(_)))))
                .map(|collection| collection.footer(can_rename)),
        };
        if archive_label.is_some() {
            let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
            let bar = egui::Frame::NONE
                .fill(colors.recessed)
                .inner_margin(egui::Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        crate::icons::Icon::FolderZip.ui(
                            ui,
                            clip_ui::ui_ext::CONTROL_ICON_SIZE,
                            colors.accent,
                        );
                        ui.label(
                            egui::RichText::new(
                                "Archive snapshot · Save As outside the archive to keep edits",
                            )
                            .small()
                            .color(colors.text_secondary),
                        );
                    });
                });
            let r = bar.response.rect;
            ui.painter().line_segment(
                [r.left_bottom(), r.right_bottom()],
                egui::Stroke::new(1.0_f32, colors.border_subtle),
            );
        }
        let ctx = ui.ctx().clone();
        let (_, chrome) = chrome.scope(&ctx, || self.render_session(ui, palette, close, copies));
        if let Some(photo) = chrome.photo.filter(|photo| photo.changed)
            && let Some(collection) = &mut self.gallery
        {
            collection.set_rating(photo.rating);
        }
        if chrome.rename_clicked
            && let (Some(path), Some(source)) = (
                self.path.clone(),
                self.editor_source().or_else(|| self.source.clone()),
            )
        {
            self.rename.begin(path, source);
        }
    }
    pub(super) fn rename_ui(&mut self, ui: &mut Ui, palette: &AppPalette) {
        if let Some((_, Err(error))) = self.rename.ui(ui, palette) {
            self.error = Some(format!("Rename: {error}"));
        }
    }

    pub(super) fn tick_rename(&mut self, ctx: &Context) {
        if let Some((old, result)) = self.rename.tick(ctx) {
            ctx.request_repaint();
            match result {
                Ok((path, source)) => {
                    match self.session.as_mut().and_then(rename_target) {
                        Some(RenameTarget::ReloadEda) => self.reload_renamed_eda(source.clone()),
                        Some(target) => target.apply(&old, &path, source.clone()),
                        None => {}
                    }
                    if let Some(collection) = &mut self.gallery {
                        collection.relocate(&old, &path);
                    }
                    self.path = Some(path.clone());
                    self.source_path = Some(path.clone());
                    self.source = Some(source);
                    self.renamed.push((old, path));
                    self.error = None;
                }
                Err(error) => self.error = Some(format!("Rename: {error}")),
            }
        }
    }
    fn reload_renamed_eda(&mut self, source: FileSource) {
        use little_clip_core::eda::CompanionScope;
        let guard = self.source_guard.clone();
        let scope = if guard.is_some() || self.archive_export_directory.is_some() {
            CompanionScope::SourceOnly
        } else {
            CompanionScope::Local
        };
        // Companion paths and simulation inputs are derived from the old filename.
        self.session = None;
        self.start_job(
            source.path().to_owned(),
            false,
            false,
            move |path, cancel| {
                super::super::search::SourceGuard::read_checked(guard.as_ref(), cancel, || {
                    source.check()?;
                    let viewer = super::super::eda::Viewer::load_scoped(path, scope, cancel)?;
                    if viewer.source() != &source {
                        return Err("Renamed design changed while reopening".into());
                    }
                    Ok((Loaded::Eda(Box::new(viewer)), Some(source)))
                })
            },
        );
    }
}

// Both availability and completion use this exhaustive binding. Snapshot
// viewers have only the shell path, which tick_rename always updates.
enum RenameTarget<'a> {
    Header,
    ReloadEda,
    Title(&'a mut String),
    Stem(&'a mut String),
    Named(&'a mut Option<PathBuf>, &'a mut String),
    Pdf(&'a mut PdfEditorState),
    Image(&'a mut ImagePreviewState),
    Audio(&'a mut AudioPreviewState),
    Timeline(&'a mut clip_studios::arrangement::Studio),
    Text(&'a mut super::super::text_editor::TextSession),
    Video(&'a mut video::Video),
    Scene(&'a mut SplatViewerState),
    Geography(&'a mut super::super::geography::Viewer),
    Book(&'a mut super::super::ebook::Viewer),
    Multisample(&'a mut super::super::multisample::Viewer),
    Archive(&'a mut super::super::container_preview::archive::Viewer),
}

fn rename_target(viewer: &mut ViewerSession) -> Option<RenameTarget<'_>> {
    use ViewerSession::*;
    Some(match viewer {
        Shared(Studio::Comparison(_))
        | EngineeringComparison(_)
        | System(_)
        | Minecraft(_)
        | Signals(_)
        | Touchstone(_)
        | RfComparison(_)
        | PacketCapture(_)
        | CanCapture(_)
        | Tags(_)
        | IqCapture(_)
        | CharacterCard(_) => return None,
        Font(_) | Notebook(_) | Toolpath(_) | PulseSignals(_) | RadioProgramming(_)
        | Flowgraph(_) | Database(_) | Calendar(_) | Reference(_) | Canvas(_) | Base(_)
        | Brushes(_) | Cartridge(_) | Mail(_) => RenameTarget::Header,
        Eda(_) => RenameTarget::ReloadEda,
        Embroidery(s) => RenameTarget::Title(&mut s.title),
        Optical(s) => RenameTarget::Title(&mut s.title),
        VcvPatch(s) => RenameTarget::Stem(&mut s.title),
        Shared(Studio::Sheet(s)) => RenameTarget::Named(&mut s.path, &mut s.title),
        Shared(Studio::Midi(s)) => RenameTarget::Named(&mut s.path, &mut s.title),
        Shared(Studio::Model(s)) => RenameTarget::Named(&mut s.path, &mut s.title),
        Shared(Studio::Pdf(s)) => RenameTarget::Pdf(s),
        Shared(Studio::Image(s)) => RenameTarget::Image(s),
        Shared(Studio::Audio(s)) => RenameTarget::Audio(s),
        Shared(Studio::Timeline(s)) => {
            if s.source()?
                .path()
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("aup"))
            {
                return None;
            }
            RenameTarget::Timeline(s)
        }
        Shared(Studio::Text(s)) => RenameTarget::Text(s),
        Video(s) => RenameTarget::Video(s),
        Shared(Studio::Scene(s)) => RenameTarget::Scene(s),
        Geography(s) => RenameTarget::Geography(s),
        Book(s) => RenameTarget::Book(s),
        Multisample(s) => RenameTarget::Multisample(s),
        Archive(s) => RenameTarget::Archive(s),
    })
}

impl RenameTarget<'_> {
    fn apply(self, old: &Path, path: &Path, source: FileSource) {
        let name = || {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        match self {
            Self::Header | Self::ReloadEda => {}
            Self::Timeline(s) => s.relocate(source),
            Self::Title(title) => {
                *title = super::super::display_path(Path::new(path.file_name().unwrap_or_default()))
            }
            Self::Stem(title) => {
                *title = path
                    .file_stem()
                    .and_then(|n| n.to_str())
                    .unwrap_or("VCV Patch")
                    .into()
            }
            Self::Named(location, title) => {
                *location = Some(path.into());
                *title = name();
            }
            Self::Pdf(s) => {
                if s.path == old {
                    s.relocate_file(path.into());
                }
                s.title = name();
            }
            Self::Image(s) => s.relocate_file(path.into(), source),
            Self::Audio(s) => s.relocate_file(path.into(), source),
            Self::Text(s) => s.relocate_file(path.into(), source),
            Self::Video(s) => s.relocate_file(path.into(), source),
            Self::Scene(s) => s.relocate_file(path.into()),
            Self::Geography(s) => s.relocate_file(old, path),
            Self::Book(s) => s.relocate_file(source),
            Self::Multisample(s) => s.relocate_file(source),
            Self::Archive(s) => s.relocate_file(source),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renamed_design_reopens_only_the_committed_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("divider.cir");
        std::fs::write(
            &path,
            "Divider\nV1 in 0 12\nR1 in out 1k\nR2 out 0 1k\n.op\n.end\n",
        )
        .unwrap();
        let mut viewers = Viewers::new(AppConfig::default());
        let ctx = Context::default();
        let original = FileSource::capture(&path).unwrap();
        let (renamed, source) =
            super::super::super::edits::rename_file(&path, "renamed.cir", &original).unwrap();
        viewers.reload_renamed_eda(source.clone());
        super::super::tests::finish_loading(&mut viewers, &ctx);
        let Some(ViewerSession::Eda(viewer)) = &viewers.session else {
            panic!("{:?}", viewers.error)
        };
        assert_eq!(viewer.source(), &source);
        assert_eq!(viewers.path.as_ref(), Some(&renamed));
        std::fs::write(&renamed, "different deck").unwrap();
        viewers.reload_renamed_eda(source);
        super::super::tests::finish_loading(&mut viewers, &ctx);
        assert!(viewers.session.is_none());
        assert!(viewers.error.is_some());
    }

    #[test]
    fn renaming_text_keeps_the_preview_and_updates_its_save_guard() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("draft.txt");
        std::fs::write(&path, "original").unwrap();
        let config = AppConfig::default();
        let mut viewer = session(
            load(&path, &config, &std::sync::atomic::AtomicBool::new(false)).unwrap(),
            path.clone(),
            &config,
            0.0,
            crate::file_source::ReadCheck::default(),
        );
        let source = FileSource::capture(&path).unwrap();
        let (destination, source) =
            super::super::super::edits::rename_file(&path, "renamed.txt", &source).unwrap();
        rename_target(&mut viewer)
            .unwrap()
            .apply(&path, &destination, source.clone());
        let ViewerSession::Shared(Studio::Text(state)) = viewer else {
            panic!()
        };
        assert_eq!(state.path(), destination);
        assert_eq!(state.file_source(), Some(source));
        assert_eq!(state.preview.content.as_str(), "original");
    }
    #[test]
    fn rename_preserves_audio_session_settings_and_rebinds_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audio.wav");
        std::fs::write(&path, "fixture").unwrap();
        let source = FileSource::capture(&path).unwrap();
        let mut state = AudioPreviewState::new(path.clone(), "audio.wav".into())
            .with_file_source(source.clone());
        state.selection = Some((0.2, 0.8));
        let mut viewer = ViewerSession::Shared(Studio::Audio(Box::new(state)));
        let (destination, source) =
            super::super::super::edits::rename_file(&path, "renamed.wav", &source).unwrap();
        rename_target(&mut viewer)
            .unwrap()
            .apply(&path, &destination, source.clone());
        let ViewerSession::Shared(Studio::Audio(state)) = viewer else {
            panic!()
        };
        assert_eq!(state.path, destination);
        assert_eq!(state.selection, Some((0.2, 0.8)));
        assert_eq!(state.file_source(), Some(source));
    }
}
