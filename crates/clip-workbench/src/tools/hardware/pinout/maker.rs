//! Standalone document history and host-owned export. Files supplies its own
//! text session, save guards and undo stack for the same studio.
use crate::tools::{art::ToolExport, history::history, view};
use clip_harness::{examples, export::Output, project::plain};
use clip_studios::harness::Maker;
use egui::{Ui, util::undoer::Undoer};
use little_clip_core::{
    BackgroundJobs, file_source::read_file_snapshot_with_source, jobs::task::Task,
};
use little_clip_core::{config::WorkbenchAppearance, palette::AppPalette};

pub(super) struct Project {
    editor: Maker,
    source: String,
    undo: Undoer<String>,
    text: bool,
    export: bool,
    path: String,
    open: bool,
    loading: Option<Task<Result<String, String>>>,
    files: ToolExport,
    format: Output,
    error: Option<String>,
}
impl Default for Project {
    fn default() -> Self {
        Self {
            editor: Maker::default(),
            source: examples::example(0),
            undo: Undoer::default(),
            text: false,
            export: false,
            open: false,
            path: String::new(),
            loading: None,
            files: Default::default(),
            format: Default::default(),
            error: None,
        }
    }
}
impl Project {
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        self.files.poll(ctx);
        if let Some(task) = &self.loading {
            if let Some(result) = task.poll() {
                self.loading = None;
                self.replace(result.map_err(|e| e.to_string()).and_then(|s| s));
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(30));
            }
        }
        if let Some(text) = self.editor.poll(ctx, &self.source) {
            self.undo.add_undo(&self.source);
            self.source = text;
            self.undo.add_undo(&self.source);
        }
        self.busy() || self.files.saving()
    }
    pub fn busy(&self) -> bool {
        self.editor.busy() || self.loading.is_some()
    }
    pub fn suspend(&mut self) {
        self.editor.suspend();
    }
    pub fn replace(&mut self, result: Result<String, String>) {
        match result {
            Ok(s) => {
                self.undo.add_undo(&self.source);
                self.source = s;
                self.undo.add_undo(&self.source);
                self.text = false;
                self.open = false;
                self.error = None;
                self.editor = Maker::default();
            }
            Err(e) => self.error = Some(e),
        }
    }
    pub fn tools(&mut self, ui: &mut Ui) {
        ui.add_enabled_ui(!self.busy(), |ui| {
            ui.menu_button("New / examples", |ui| {
                for (i, (title, _)) in examples::EXAMPLES.iter().enumerate().rev() {
                    if ui.button(*title).clicked() {
                        self.replace(Ok(examples::example(i)));
                        ui.close();
                    }
                }
            });
            ui.toggle_value(&mut self.open, "Open");
            history(ui, &mut self.undo, &mut self.source);
            ui.toggle_value(&mut self.text, "Source");
            ui.toggle_value(&mut self.export, "Export");
        });
    }
    pub fn show(&mut self, ui: &mut Ui) {
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if self.open {
            self.open_copy(ui);
        }
        if self.loading.is_some() {
            ui.spinner();
            return;
        }
        if self.export {
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("harness-output")
                    .selected_text(self.format.filename())
                    .show_ui(ui, |ui| {
                        for &format in Output::ALL {
                            ui.selectable_value(&mut self.format, format, format.filename());
                        }
                    });
                let format = self.format;
                let source = self.source.clone();
                self.files
                    .bytes_export(ui, format.filename(), move |_| format.bytes(&source));
                view::copy_action(ui, "Copy project", true, || self.source.clone());
                view::copy_action(ui, "Copy plain WireViz", true, || {
                    plain(&self.source).to_owned()
                });
            });
            self.files.export_status(ui, &[self.format.filename()]);
            ui.separator();
        }
        if self.text {
            ui.weak("Edit WireViz here. The first # clip-harness-v1 line holds parts, positions and test records. Paste a complete project to replace everything.");
            egui::ScrollArea::both().show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.source)
                        .code_editor()
                        .desired_width(ui.available_width())
                        .desired_rows(30),
                );
            });
        } else {
            let mode = if ui.visuals().dark_mode {
                WorkbenchAppearance::Dark
            } else {
                WorkbenchAppearance::Light
            };
            self.editor
                .show(ui, &self.source, &AppPalette::for_appearance(mode));
        }
    }
    fn open_copy(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.path)
                    .hint_text("Absolute path to a WireViz project")
                    .desired_width(360.),
            );
            let path = std::path::PathBuf::from(&self.path);
            if ui
                .add_enabled(
                    !self.busy() && path.is_absolute(),
                    egui::Button::new("Open copy"),
                )
                .clicked()
            {
                self.loading = Some(Task::start(
                    BackgroundJobs::global(),
                    std::time::Duration::from_secs(4),
                    move |_| {
                        let (bytes, _) = read_file_snapshot_with_source(&path, 256 * 1024)
                            .map_err(|e| e.to_string())?;
                        let source = String::from_utf8(bytes).map_err(|e| e.to_string())?;
                        clip_harness::wireviz::edits::Editable::parse(&source)?;
                        Ok(source)
                    },
                ));
                ui.ctx().request_repaint();
            }
            ui.weak("To edit the original in place, open it in Files.");
        });
    }
}
