//! A project import reads only a bounded JSON snapshot. An in-flight read
//! cannot overwrite changes made while a slow drive or the chooser was open.
use super::{
    Cabinet, Section,
    design::{PROJECT_BYTES, Project},
    view,
};
use crate::{BackgroundJobs, tools::file_input::choose_file};
use egui::{Context, Ui};
use little_clip_core::{file_source::read_file_snapshot, jobs::task::Task};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Default)]
pub(super) struct Import {
    pub hovering: bool,
    job: Option<Pending>,
    path: String,
    text: String,
    error: Option<String>,
}

struct Pending {
    before: Project,
    read: Task<Result<Option<Project>, String>>,
}

fn read(path: &Path) -> Result<Project, String> {
    let bytes = read_file_snapshot(path, PROJECT_BYTES).map_err(|e| {
        format!(
            "Open a speaker JSON file up to {} KiB. {e}",
            PROJECT_BYTES / 1024
        )
    })?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "Expected a UTF-8 JSON project.")?;
    Project::read(text)
}

impl Cabinet {
    pub(in super::super) fn poll(&mut self, ctx: &Context, path: Option<PathBuf>, hovering: bool) {
        self.export.poll(ctx);
        self.import.hovering = hovering;
        if let Some(path) = path {
            self.open(Some(path));
        }
        let Some(job) = &self.import.job else {
            return;
        };
        let Some(result) = job.read.poll() else {
            ctx.request_repaint_after(Duration::from_millis(35));
            return;
        };
        let before = job.before;
        self.import.job = None;
        match result.map_err(|e| e.to_string()).and_then(|v| v) {
            Ok(None) => {}
            Ok(Some(p)) if self.project == before => self.install(p),
            Ok(Some(p)) => {
                self.import.text = serde_json::to_string_pretty(&p).unwrap_or_default();
                self.import.error = Some(
                    "The design changed while opening the file. Use Load JSON below to replace it."
                        .into(),
                );
                self.section = Section::Project;
            }
            Err(e) => {
                self.import.error = Some(e);
                self.section = Section::Project;
            }
        }
    }

    fn open(&mut self, path: Option<PathBuf>) {
        self.import.error = None;
        let work = Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
            let path = match path {
                Some(path) => Some(path),
                None => choose_file(
                    &[
                        "--title=Open speaker project",
                        "--file-filter=Speaker project | *.json",
                    ],
                    cancel,
                )?,
            };
            path.as_deref().map(read).transpose()
        });
        self.import.job = Some(Pending {
            before: self.project,
            read: work,
        });
    }

    fn install(&mut self, project: Project) {
        self.undo.add_undo(&self.project);
        self.project = project;
        self.front = Default::default();
        self.switch_error = None;
        self.import.error = None;
        self.section = Section::Box;
    }

    pub(super) fn transfer(&mut self, ui: &mut Ui) {
        ui.strong("Speaker project");
        let chooser = clip_studios::ui_ext::is_zenity_available();
        if !chooser {
            ui.add(
                egui::TextEdit::singleline(&mut self.import.path)
                    .desired_width(f32::INFINITY)
                    .hint_text("Existing JSON file path"),
            );
        }
        let ready = self.import.job.is_none();
        let snapshot = self.project;
        ui.horizontal_wrapped(|ui| {
            let allowed = ready && (chooser || !self.import.path.trim().is_empty());
            if ui
                .add_enabled(
                    allowed,
                    egui::Button::new(if chooser { "Open…" } else { "Open" }),
                )
                .clicked()
            {
                self.open((!chooser).then(|| PathBuf::from(self.import.path.trim())));
            }
            if !ready {
                ui.spinner();
            }
            self.export.bytes_export(ui, "speaker.json", move |_| {
                serde_json::to_vec_pretty(&snapshot).map_err(|e| e.to_string())
            });
        });
        self.export.export_status(ui, &["speaker.json"]);
        ui.weak("Drop a project anywhere on this page. Files include the drivers, cabinet, wiring, filter and baffle layout.");
        if let Some(error) = &self.import.error {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        }
        ui.separator();
        ui.strong("Edit or paste JSON");
        ui.horizontal_wrapped(|ui| {
            view::copy_action(ui, "Copy JSON", true, || {
                serde_json::to_string_pretty(&snapshot).unwrap_or_default()
            });
            if ui.button("Edit current").clicked() {
                self.import.text = serde_json::to_string_pretty(&snapshot).unwrap_or_default();
                self.import.error = None;
            }
            ui.weak("Metric units");
        });
        egui::ScrollArea::vertical()
            .id_salt("project_editor")
            .max_height((ui.available_height() - 57.).max(130.))
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.import.text)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(12)
                        .char_limit(PROJECT_BYTES + 1)
                        .hint_text("Paste a speaker project here"),
                );
            });
        ui.horizontal_wrapped(|ui| {
            if view::primary(
                ui,
                "Load JSON",
                ready && !self.import.text.trim().is_empty(),
            ) {
                match Project::read(&self.import.text) {
                    Ok(p) => self.install(p),
                    Err(e) => self.import.error = Some(e),
                }
            }
            if ui.button("Clear text").clicked() {
                self.import.text.clear();
                self.import.error = None;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::Instant};

    #[test]
    fn guarded_json_round_trip_rejects_oversized_and_invalid_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("speaker.json");
        let mut p = Project::default();
        p.set_count(4, true);
        p.series = 2;
        fs::write(&path, serde_json::to_vec_pretty(&p).unwrap()).unwrap();
        assert_eq!(read(&path).unwrap(), p);
        fs::write(&path, [b' '; PROJECT_BYTES + 1]).unwrap();
        let message = read(&path).unwrap_err();
        assert!(message.contains("JSON") && message.contains("16 KiB"));
        fs::write(&path, [0xff; 2]).unwrap();
        assert!(read(&path).is_err());
        fs::write(&path, "{}").unwrap();
        assert!(read(&path).is_err());
    }

    #[test]
    fn a_drop_preserves_newer_edits_and_can_be_undone_after_loading() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub.json");
        let mut p = Project::default();
        p.set_count(2, true);
        fs::write(&path, serde_json::to_vec(&p).unwrap()).unwrap();
        let ctx = Context::default();
        let mut cab = Cabinet::default();
        let deadline = Instant::now() + Duration::from_secs(5);
        for changed in [true, false] {
            cab.open(Some(path.clone()));
            if changed {
                cab.project.width += 1.;
            }
            let before = cab.project;
            while cab.import.job.is_some() {
                assert!(Instant::now() < deadline);
                cab.poll(&ctx, None, false);
                std::thread::yield_now();
            }
            if changed {
                assert_eq!(cab.project, before);
                assert!(cab.import.error.is_some());
                assert_eq!(Project::read(&cab.import.text).unwrap(), p);
            } else {
                assert_eq!(cab.project, p);
                assert!(cab.import.error.is_none());
                assert_eq!(cab.undo.undo(&cab.project), Some(&before));
            }
        }
    }
}
