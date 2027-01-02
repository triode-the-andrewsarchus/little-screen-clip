use super::*;

impl WorkbenchApp {
    pub(crate) fn retain_current_image_session(&mut self) -> bool {
        if let Some(ViewerSession::Shared(Studio::Text(state))) = self.viewer.as_mut()
            && !state.request_close()
        {
            return false;
        }
        if let Some(ViewerSession::Shared(state)) = &mut self.viewer {
            if state.writes_pending() || state.timeline_dirty() {
                return false;
            }
            state.stop_playback();
        }
        if let Some(ViewerSession::Shared(Studio::Image(state))) = self.viewer.as_mut()
            && !state.session_snapshots_ready()
        {
            return false;
        }
        if let Some(ViewerSession::Shared(Studio::Image(mut state))) = self.viewer.take() {
            let key = self.active_image_key.take();
            let edited = !state.undo_stack.is_empty()
                || !state.redo_stack.is_empty()
                || state.current_rgba.as_ref() != state.original_rgba.as_ref();
            state.suspend_pending_work();
            if let Some(key) = key.filter(|_| edited) {
                self.retained_image_session = Some((key, state));
            }
        }
        true
    }

    pub(crate) fn start_image_item_load(&mut self, item: &ClipItem, image_path: Option<PathBuf>) {
        let key = ImageSessionKey::ClipboardItem(item.id);
        if self.restore_image_session(&key) {
            return;
        }
        let source = ImageLoadSource::from_item(item, image_path);
        match source {
            Ok(source) => self.start_image_load_with_key(source, Some(key)),
            Err(error) => {
                self.cancel_preview_loads();
                self.active_image_key = None;
                self.set_status_message(format!("Image preview failed: {error}"));
            }
        }
    }

    pub(super) fn start_clipboard_image_file(&mut self, id: uuid::Uuid, path: PathBuf) {
        let key = ImageSessionKey::ClipboardItem(id);
        if !self.restore_image_session(&key) {
            self.start_image_load_with_key(ImageLoadSource::File(path), Some(key));
        }
    }

    pub(crate) fn start_image_load(&mut self, source: ImageLoadSource) {
        self.start_image_load_with_key(source, None);
    }

    pub(crate) fn start_image_load_with_key(
        &mut self,
        source: ImageLoadSource,
        key: Option<ImageSessionKey>,
    ) {
        let reusable = if key.is_none() {
            self.active_image_key
                .iter()
                .filter(|_| matches!(self.viewer, Some(ViewerSession::Shared(Studio::Image(_)))))
                .chain(self.retained_image_session.iter().map(|(key, _)| key))
                .cloned()
                .collect()
        } else {
            self.retained_image_session = None;
            Vec::new()
        };
        self.prepare_preview_load();
        self.image_load_job = Some(ImageLoadJob::new_with_key(source, key, reusable));
        self.clear_status_message();
    }

    pub(crate) fn restore_image_session(&mut self, key: &ImageSessionKey) -> bool {
        if self.active_image_key.as_ref() == Some(key)
            && matches!(self.viewer, Some(ViewerSession::Shared(Studio::Image(_))))
        {
            self.cancel_preview_loads();
            return true;
        }
        let Some((cached_key, state)) = self.retained_image_session.take() else {
            return false;
        };
        if cached_key == *key {
            self.cancel_preview_loads();
            self.viewer = Some(ViewerSession::Shared(Studio::Image(state)));
            self.active_image_key = Some(key.clone());
            self.clear_status_message();
            true
        } else {
            drop(state);
            false
        }
    }

    pub(crate) fn poll_image_load(&mut self, ctx: &egui::Context) {
        // A startup image occupies its FIFO position; jobs behind the active
        // viewer remain queued and cannot publish into the foreground.
        let startup = self.image_load_job.is_none();
        let job = if let Some(job) = &self.image_load_job {
            job
        } else if let Some(ViewerSession::ImageLoading(job)) = &self.viewer {
            job
        } else {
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
        self.image_load_job = None;
        match result {
            Ok(Ok(ImageLoadResult::Reuse(key))) => {
                if !self.restore_image_session(&key) {
                    self.set_status_message("Image session expired before it could be reopened");
                }
            }
            Ok(Ok(ImageLoadResult::Decoded {
                data,
                path,
                title,
                key,
            })) => {
                self.viewer = None;
                self.active_image_key = None;
                self.retained_image_session = None;
                self.viewer = Some(ViewerSession::Shared(Studio::Image(Box::new(
                    ImagePreviewState::from_decoded(*data, path, title, &self.config),
                ))));
                self.active_image_key = key;
                self.status_msg.clear();
            }
            failure => {
                self.set_status_message(match failure {
                    Ok(Err(error)) => format!("Image preview failed: {error}"),
                    Err(error) => format!("Image preview failed: {error}"),
                    Ok(Ok(_)) => unreachable!(),
                });
                if startup {
                    self.advance_startup();
                }
            }
        }
        ctx.request_repaint();
    }
}
