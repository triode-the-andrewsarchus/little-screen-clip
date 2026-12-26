use super::*;

impl WorkbenchApp {
    pub(crate) fn start_text_file_load(&mut self, path: PathBuf) {
        self.prepare_preview_load();
        self.text_load_job = Some(TextPreviewLoadJob::from_file(
            path,
            self.config.clone(),
            false,
            false,
        ));
        self.clear_status_message();
    }

    pub(crate) fn start_file_map_or_text_load(&mut self, path: PathBuf) {
        self.prepare_preview_load();
        self.text_load_job = Some(TextPreviewLoadJob::from_file(
            path,
            self.config.clone(),
            true,
            false,
        ));
        self.clear_status_message();
    }

    pub(crate) fn start_text_preview_load(&mut self, content: String, title: Option<String>) {
        self.prepare_preview_load();
        self.text_load_job = Some(TextPreviewLoadJob::from_text(
            content,
            title,
            self.config.clone(),
        ));
        self.clear_status_message();
    }

    pub(crate) fn start_shared_text_preview_load(&mut self, content: Arc<String>, title: String) {
        self.prepare_preview_load();
        self.text_load_job = Some(TextPreviewLoadJob::from_shared_text(
            content,
            title,
            self.config.clone(),
        ));
        self.clear_status_message();
    }

    pub(crate) fn prepare_preview_load(&mut self) {
        self.link_back = None;
        if matches!(self.viewer, Some(ViewerSession::ImageLoading(_))) {
            self.replace_viewer(None);
        } else {
            self.cancel_preview_loads();
        }
    }

    pub(crate) fn cancel_preview_loads(&mut self) {
        self.image_load_job = None;
        self.text_load_job = None;
        self.linked_document = None;
        if let Some((ticket, _, _)) = self.spreadsheet_load_job.take() {
            ticket.cancel();
        }
        if let Some((ticket, _)) = self.midi_load_job.take() {
            ticket.cancel();
        }
        if let Some((ticket, _)) = self.office_load_job.take() {
            ticket.cancel();
        }
    }

    pub(crate) fn poll_preview_loads(&mut self, ctx: &egui::Context) {
        self.poll_image_load(ctx);
        self.poll_text_load(ctx);
        self.poll_office_document_load(ctx);
        // Only a link from the foreground document may replace it. Unrelated
        // queued previews still have to wait for that document to close.
        if self.in_app_prompt.is_none()
            && (self.viewer.is_none() || self.linked_document.is_some())
            && self.image_load_job.is_none()
            && self.text_load_job.is_none()
            && self.office_load_job.is_none()
        {
            if self.spreadsheet_load_job.is_some() {
                self.poll_spreadsheet_load(ctx);
            } else {
                self.poll_midi_load(ctx);
            }
        }
        if !self.preview_load_pending() {
            self.linked_document = None;
        }
    }

    pub(crate) fn poll_text_load(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.text_load_job else {
            return;
        };
        let result = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(40));
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(JobError::Cancelled),
        };
        self.text_load_job = None;
        let linked = self.linked_document.take();
        match result {
            Ok(Ok(TextPreviewLoadResult::Preview(mut state))) => {
                self.link_back = None;
                if let Some(linked) = linked {
                    state.apply_markdown_navigation(linked);
                }
                self.replace_viewer(Some(ViewerSession::Text(*state)));
                self.clear_status_message();
            }
            Ok(Ok(TextPreviewLoadResult::Editor(mut state))) => {
                self.link_back = None;
                if let Some(linked) = linked {
                    state.preview.apply_markdown_navigation(linked);
                }
                self.replace_viewer(Some(ViewerSession::Shared(Studio::Text(state))));
                self.clear_status_message();
            }
            Ok(Ok(TextPreviewLoadResult::OpenMap(path))) => self.open_geography_file(&path),
            Ok(Ok(TextPreviewLoadResult::OpenLocation(location))) => {
                self.open_clipboard_location(location)
            }
            Ok(Ok(TextPreviewLoadResult::OpenClipboardFile(path))) => {
                self.open_slot_file_preview(&path, false)
            }
            Ok(Ok(TextPreviewLoadResult::OpenClipboardImage(id, path))) => {
                self.start_clipboard_image_file(id, path)
            }
            Ok(Ok(TextPreviewLoadResult::OpenClipboardAudio(path, title))) => {
                self.open_clipboard_audio(path, title)
            }
            Ok(Ok(TextPreviewLoadResult::TrySpreadsheet(content, title))) => {
                self.start_spreadsheet_load(SpreadsheetLoadSource::Text { content, title })
            }
            Ok(Ok(TextPreviewLoadResult::UnsupportedFile)) => {
                if linked.is_some() {
                    self.set_status_message("Text preview failed: unsupported linked file");
                }
            }
            Ok(Err(error)) => self.set_status_message(format!("Text preview failed: {error}")),
            Err(error) => self.set_status_message(format!("Text preview failed: {error}")),
        }
        if self.viewer.is_none()
            && self.text_load_job.is_none()
            && self.spreadsheet_load_job.is_none()
            && self.midi_load_job.is_none()
            && self.office_load_job.is_none()
            && self.image_load_job.is_none()
            && !self.startup_file_loads.is_empty()
        {
            self.advance_startup();
        }
        ctx.request_repaint();
    }

    pub(crate) fn start_spreadsheet_load(&mut self, source: SpreadsheetLoadSource) {
        self.prepare_preview_load();
        let fallback = match &source {
            SpreadsheetLoadSource::Text { content, title } => {
                Some((Arc::clone(content), title.clone()))
            }
            SpreadsheetLoadSource::File(_) => None,
        };
        let job = BackgroundJobs::global().submit(Duration::from_secs(30), move || match source {
            SpreadsheetLoadSource::File(path) => {
                if is_trajectory_file(&path)? {
                    return Ok(SpreadsheetLoadResult::OpenMap(path));
                }
                load_spreadsheet(&path).map(|data| SpreadsheetLoadResult::Sheet(data, Some(path)))
            }
            SpreadsheetLoadSource::Text { content, .. } => detect_csv_text(&content)
                .map(|data| SpreadsheetLoadResult::Sheet(data, None))
                .ok_or_else(|| "Clipboard text is not a valid table".to_string()),
        });
        self.spreadsheet_load_job = Some((job.0, job.1, fallback));
        self.status_msg.clear();
    }

    pub(crate) fn poll_spreadsheet_load(&mut self, ctx: &egui::Context) {
        let Some((_, receiver, _)) = &self.spreadsheet_load_job else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(80));
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(JobError::Cancelled),
        };
        let (_, _, fallback) = self.spreadsheet_load_job.take().unwrap();
        match result {
            Ok(Ok(SpreadsheetLoadResult::Sheet(data, path))) => {
                self.replace_viewer(Some(ViewerSession::Shared(Studio::Sheet(
                    SpreadsheetViewerState::new(data, path),
                ))));
                ctx.request_repaint();
            }
            Ok(Ok(SpreadsheetLoadResult::OpenMap(path))) => self.open_geography_file(&path),
            failure => {
                if let Some((content, title)) = fallback {
                    self.start_shared_text_preview_load(content, title);
                } else {
                    self.set_status_message(match failure {
                        Ok(Err(error)) => format!("Spreadsheet: {error}"),
                        Err(error) => format!("Spreadsheet load failed: {error}"),
                        Ok(Ok(_)) => unreachable!(),
                    });
                    if self.viewer.is_none() && !self.startup_file_loads.is_empty() {
                        self.advance_startup();
                    }
                    ctx.request_repaint();
                }
            }
        }
    }

    pub(crate) fn start_midi_load(&mut self, path: PathBuf) {
        self.prepare_preview_load();
        let (ticket, receiver) = BackgroundJobs::global()
            .submit(Duration::from_secs(30), move || {
                MidiData::parse_file(&path).map(|data| (data, path))
            });
        self.midi_load_job = Some((ticket, receiver));
        self.status_msg.clear();
    }

    pub(crate) fn poll_midi_load(&mut self, ctx: &egui::Context) {
        let Some((_, receiver)) = &self.midi_load_job else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(80));
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(JobError::Cancelled),
        };
        self.midi_load_job = None;
        match result {
            Ok(Ok((data, path))) => {
                self.replace_viewer(Some(ViewerSession::Shared(Studio::Midi(
                    MidiViewerState::from_parsed_file(path, data),
                ))));
                ctx.request_repaint();
            }
            Ok(Err(error)) => self.set_status_message(format!("MIDI load failed: {error}")),
            Err(error) => self.set_status_message(format!("MIDI load failed: {error}")),
        }
    }

    pub(crate) fn open_spreadsheet_item(&mut self, slot: SlotId) {
        let source = self.state.get(slot).and_then(|item| {
            if let Some(path) = self
                .palette_item(item)
                .and_then(|item| item.file.clone())
                .filter(|p| is_spreadsheet_file(p))
            {
                Some(SpreadsheetLoadSource::File(path))
            } else {
                match &item.payload {
                    ClipPayload::Text(text) | ClipPayload::Markdown(text) => {
                        Some(SpreadsheetLoadSource::Text {
                            content: Arc::new(text.clone()),
                            title: item.title.clone(),
                        })
                    }
                    _ => None,
                }
            }
        });
        if let Some(source) = source {
            self.start_spreadsheet_load(source);
        }
    }

    pub(crate) fn start_office_document_load(&mut self, path: PathBuf) {
        self.prepare_preview_load();
        let config = self.config.clone();
        let (ticket, receiver) =
            BackgroundJobs::global().submit(Duration::from_secs(60), move || {
                let source = crate::file_source::FileSource::capture(&path)?;
                let title = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "document".to_string());
                match little_clip_core::document::prepare_office_preview(&path)? {
                    little_clip_core::document::PreparedOfficePreview::Pdf {
                        pdf_path,
                        workspace,
                    } => Ok(OfficeLoadResult::Pdf {
                        pdf_path,
                        workspace,
                        title,
                    }),
                    little_clip_core::document::PreparedOfficePreview::Markdown(content) => {
                        source.check()?;
                        let mut preview = clip_studios::text_editor::TextSession::from_markdown(
                            &path, content, &config,
                        )
                        .preview;
                        preview.set_markdown_asset_scope(
                            text_preview::MarkdownAssetScope::for_source(source),
                        );
                        Ok(OfficeLoadResult::Markdown(Box::new(preview)))
                    }
                }
            });
        self.office_load_job = Some((ticket, receiver));
        self.clear_status_message();
    }

    pub(crate) fn poll_office_document_load(&mut self, ctx: &egui::Context) {
        let Some((_, receiver)) = &self.office_load_job else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(80));
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(JobError::Cancelled),
        };
        self.office_load_job = None;
        match result {
            Ok(Ok(OfficeLoadResult::Pdf {
                pdf_path,
                workspace,
                title,
            })) => {
                let state = PdfEditorState::new(pdf_path)
                    .with_title(title)
                    .with_office_workspace(workspace)
                    .with_protected_outputs();
                self.replace_viewer(Some(ViewerSession::Shared(Studio::Pdf(state.into()))));
                ctx.request_repaint();
            }
            Ok(Ok(OfficeLoadResult::Markdown(mut state))) => {
                self.link_back = None;
                if let Some(linked) = self.linked_document.take() {
                    state.apply_markdown_navigation(linked);
                }
                self.replace_viewer(Some(ViewerSession::Text(*state)));
                ctx.request_repaint();
            }
            Ok(Err(err)) => {
                self.set_status_message(format!("Document preview: {err}"));
            }
            Err(err) => {
                self.set_status_message(format!("Document preview failed: {err}"));
            }
        }
    }
}
