//! Workbench startup, links and host close policy for the shared timeline.
use super::*;
use clip_studios::{arrangement, text_preview::MarkdownNavigation};
use little_clip_core::{eda::CompanionScope, jobs::task::Task};

pub(crate) type TimelineLoad = Task<Result<arrangement::Opened, String>>;

pub(crate) enum Leave {
    Window,
    Viewer,
    Link(MarkdownNavigation),
}

impl WorkbenchApp {
    pub(crate) fn start_timeline(&mut self, path: Option<PathBuf>) {
        self.prepare_preview_load();
        self.clear_status_message();
        let Some(path) = path else {
            let folder = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| ".".into());
            let timeline = arrangement::Studio::blank(folder);
            self.replace_viewer(Some(ViewerSession::Shared(Studio::Timeline(Box::new(
                timeline,
            )))));
            return;
        };
        self.timeline_load = Some(Task::start_unbounded(
            BackgroundJobs::global(),
            move |cancel| {
                arrangement::open(&path, &Default::default(), CompanionScope::Local, cancel)
            },
        ));
    }

    pub(super) fn poll_timeline(&mut self, ctx: &egui::Context) {
        let Some(result) = self.timeline_load.as_ref().and_then(Task::poll) else {
            ctx.request_repaint_after(Duration::from_millis(30));
            return;
        };
        self.timeline_load = None;
        match result.map_err(|e| e.to_string()).and_then(|v| v) {
            Ok(opened) => {
                let state = arrangement::Studio::opened(opened);
                self.replace_viewer(Some(ViewerSession::Shared(Studio::Timeline(Box::new(
                    state,
                )))));
            }
            Err(e) => {
                self.set_status_message(format!("Timeline load failed: {e}"));
                if self.viewer.is_none() {
                    self.advance_startup();
                }
            }
        }
        ctx.request_repaint();
    }

    /// Catch compositor close requests before tools finish their own shutdown.
    pub(super) fn hold_studio_window(&mut self, ctx: &egui::Context) -> bool {
        if ctx.input(|i| i.viewport().close_requested())
            && let Some(ViewerSession::Shared(state)) = &self.viewer
            && (state.timeline_dirty() || state.writes_pending())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.leave_studio = Some(Leave::Window);
        }
        matches!(self.leave_studio, Some(Leave::Window))
    }

    pub(super) fn guard_studio(
        &mut self,
        ctx: &egui::Context,
        close: &mut bool,
        back: &mut Option<MarkdownNavigation>,
    ) -> bool {
        let Some(ViewerSession::Shared(state)) = &self.viewer else {
            return false;
        };
        let pending = state.writes_pending();
        let dirty = state.timeline_dirty();
        if dirty && self.leave_studio.is_none() {
            self.leave_studio = if *close {
                Some(Leave::Viewer)
            } else {
                back.take().map(Leave::Link)
            };
        }
        if self.leave_studio.is_none() {
            return false;
        }
        self.pending_image_close = false;
        ctx.request_repaint_after(Duration::from_millis(30));
        if pending || dirty {
            let prompt =
                egui::Modal::new(egui::Id::unique("leave_workbench_timeline")).show(ctx, |ui| {
                    if pending {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Waiting for the editor to finish…");
                        });
                    } else {
                        ui.heading("Discard timeline changes?");
                        ui.label("Keep editing to save the project before closing.");
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Keep editing").clicked() {
                            ui.close();
                        }
                        !pending && ui.button("Discard changes").clicked()
                    })
                    .inner
                });
            if prompt.should_close() {
                self.leave_studio = None;
                return true;
            }
            if !prompt.inner {
                return true;
            }
        }
        let action = self.leave_studio.take().unwrap();
        // Drop a dirty timeline only after an explicit discard. This also
        // allows the next viewer to pass the background replacement guard.
        if dirty {
            self.viewer = None;
        }
        *close = matches!(action, Leave::Viewer);
        match action {
            Leave::Window => {
                self.tools.resume_close();
                true
            }
            Leave::Link(target) => {
                *back = Some(target);
                false
            }
            Leave::Viewer => false,
        }
    }
}
