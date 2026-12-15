use super::{
    Job, Source,
    ndef_form::{Form, Kind},
    poll,
};
use crate::file_manager::preview_job::Task;
use egui::{Button, ScrollArea, Ui};
use little_clip_core::{
    engineering::tags::ndef::{self, RecordData, Records},
    file_source::create_file_in,
    kernel_interface::pin_content_directory,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) struct Editor {
    pub open: bool,
    records: Vec<RecordData>,
    saved: Vec<RecordData>,
    selected: Option<usize>,
    draft: Option<Form>,
    output: Option<Output>,
    write: Option<Job<PathBuf>>,
    message: Option<Result<String, String>>,
}

#[derive(Clone, Copy)]
enum OutputKind {
    Message,
    TagCopy,
}

struct Output {
    kind: OutputKind,
    name: String,
}

impl Editor {
    pub fn new(records: &Records) -> Self {
        let records: Vec<_> = records
            .entries
            .iter()
            .map(|record| record.data.clone())
            .collect();
        Self {
            open: false,
            saved: records.clone(),
            records,
            selected: None,
            draft: None,
            output: None,
            write: None,
            message: None,
        }
    }

    pub fn dirty(&self) -> bool {
        self.draft.is_some() || self.records != self.saved
    }

    pub fn busy(&self) -> bool {
        self.write.is_some()
    }

    pub fn poll(&mut self) {
        if let Some(result) = poll(&mut self.write) {
            self.message = Some(result.map(|path| {
                self.output = None;
                self.saved.clone_from(&self.records);
                let name = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy();
                format!("Saved {name}")
            }));
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, source: &Arc<Source>, tag_copy: bool) {
        if self.busy() {
            ui.weak("Writing NDEF…");
            return;
        }
        if let Some(message) = &self.message {
            match message {
                Ok(message) => {
                    ui.label(message);
                }
                Err(error) => {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
            }
        }
        if self.output.is_some() {
            self.output_form(ui, source);
        } else if self.draft.is_some() {
            self.record_form(ui);
        } else {
            self.contents(ui, source, tag_copy);
        }
    }

    fn contents(&mut self, ui: &mut Ui, source: &Arc<Source>, tag_copy: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.menu_button("Add record", |ui| {
                for &kind in Kind::ALL {
                    if ui
                        .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, kind.label()))
                        .clicked()
                    {
                        self.draft = Some(Form::new(kind));
                        self.message = None;
                        ui.close();
                    }
                }
            });
            for (kind, label) in [
                (OutputKind::Message, "Export NDEF…"),
                (OutputKind::TagCopy, "Save Type 2 tag copy…"),
            ] {
                if matches!(kind, OutputKind::TagCopy) && !tag_copy {
                    continue;
                }
                if ui
                    .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, label))
                    .clicked()
                {
                    self.output = Some(Output {
                        kind,
                        name: kind.default_name(&source.path),
                    });
                    self.message = None;
                }
            }
        });
        if self.records.is_empty() {
            ui.weak("No records");
            return;
        }
        self.record_actions(ui);
        ScrollArea::vertical()
            .id_salt("ndef record order")
            .show(ui, |ui| {
                for (index, record) in self.records.iter().enumerate() {
                    let (title, value) = record.summary();
                    let first_line = value.lines().next().unwrap_or_default();
                    let label = format!("{title} · {first_line}");
                    let row = ui
                        .add(
                            clip_ui::buttons::selection_button(
                                None,
                                &label,
                                self.selected == Some(index),
                                clip_ui::ui_appearance::palette_for_ui(ui),
                            )
                            .truncate(),
                        )
                        .on_hover_text(label);
                    if row.clicked() {
                        self.selected = Some(index);
                    }
                    if row.double_clicked() {
                        self.draft = Some(Form::edit(index, record));
                        self.message = None;
                    }
                }
            });
    }

    fn record_actions(&mut self, ui: &mut Ui) {
        let selected = self.selected;
        let (edit, remove, prior, next) = ui
            .horizontal_wrapped(|ui| {
                (
                    ui.add_enabled(selected.is_some(), Button::new("Edit record").small())
                        .clicked(),
                    ui.add_enabled(selected.is_some(), Button::new("Remove record").small())
                        .clicked(),
                    ui.add_enabled(
                        selected.is_some_and(|index| index > 0),
                        Button::new("Move up").small(),
                    )
                    .clicked(),
                    ui.add_enabled(
                        selected.is_some_and(|index| index + 1 < self.records.len()),
                        Button::new("Move down").small(),
                    )
                    .clicked(),
                )
            })
            .inner;
        let Some(index) = selected else { return };
        if edit {
            self.draft = Some(Form::edit(index, &self.records[index]));
            self.message = None;
        } else if remove {
            self.records.remove(index);
            self.selected = index
                .checked_sub(1)
                .or_else(|| (!self.records.is_empty()).then_some(0));
        } else if prior || next {
            let target = if prior { index - 1 } else { index + 1 };
            self.records.swap(index, target);
            self.selected = Some(target);
        }
    }

    fn record_form(&mut self, ui: &mut Ui) {
        let Some(draft) = &mut self.draft else { return };
        ScrollArea::vertical()
            .id_salt("ndef record editor")
            .show(ui, |ui| {
                draft.ui(ui);
            });
        let mut apply = false;
        let mut cancel = false;
        ui.horizontal(|ui| {
            apply = ui
                .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(
                    ui,
                    if draft.index.is_some() {
                        "Apply record"
                    } else {
                        "Add record"
                    },
                ))
                .clicked();
            cancel = ui
                .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Cancel"))
                .clicked();
        });
        if apply {
            match draft.encode() {
                Ok(record) => {
                    let index = draft.index.unwrap_or(self.records.len());
                    let mut updated = self.records.clone();
                    if index == updated.len() {
                        updated.push(record);
                    } else {
                        updated[index] = record;
                    }
                    match ndef::encode(&updated) {
                        Ok(_) => {
                            self.records = updated;
                            self.selected = Some(index);
                            self.draft = None;
                            self.message = None;
                        }
                        Err(error) => self.message = Some(Err(error.to_string())),
                    }
                }
                Err(error) => self.message = Some(Err(error)),
            }
        } else if cancel {
            self.draft = None;
            self.message = None;
        }
    }

    fn output_form(&mut self, ui: &mut Ui, source: &Arc<Source>) {
        let Some(output) = &mut self.output else {
            return;
        };
        ui.horizontal(|ui| {
            ui.label("Save as");
            ui.add(egui::TextEdit::singleline(&mut output.name).desired_width(330.0));
        });
        let folder = source.path.parent().unwrap_or(Path::new("."));
        ui.weak(format!("Folder · {}", folder.display()));
        let (save, cancel) = ui
            .horizontal(|ui| {
                (
                    ui.add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Save new file"))
                        .clicked(),
                    ui.add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Cancel"))
                        .clicked(),
                )
            })
            .inner;
        if save {
            let kind = output.kind;
            match output.destination(folder) {
                Ok(path) => self.start_write(ui, source.clone(), kind, path),
                Err(error) => self.message = Some(Err(error)),
            }
        }
        if cancel {
            self.output = None;
            self.message = None;
        }
    }

    fn start_write(&mut self, ui: &Ui, source: Arc<Source>, kind: OutputKind, path: PathBuf) {
        let records = self.records.clone();
        let ctx = ui.ctx().clone();
        self.message = None;
        self.write = Some(Task::start_unbounded(
            crate::desktop_ipc::mutation_jobs(),
            move |cancel| {
                let result = (|| {
                    let parent = path.parent().ok_or("Missing destination folder")?;
                    let directory =
                        pin_content_directory(parent).map_err(|error| error.to_string())?;
                    let bytes = match kind {
                        OutputKind::Message => {
                            ndef::encode(&records).map_err(|error| error.to_string())?
                        }
                        OutputKind::TagCopy => source.read(cancel, |input| {
                            ndef::update_type2_image(input, &records, cancel)
                        })?,
                    };
                    create_file_in(&path, &bytes, &directory)?;
                    Ok(path)
                })();
                ctx.request_repaint();
                result
            },
        ));
    }
}

impl OutputKind {
    fn extension(self) -> &'static str {
        match self {
            Self::Message => "ndef",
            Self::TagCopy => "nfc",
        }
    }

    fn default_name(self, source: &Path) -> String {
        let stem = source.file_stem().unwrap_or_default().to_string_lossy();
        let suffix = match self {
            Self::Message => "records",
            Self::TagCopy => "edited",
        };
        format!("{stem} - {suffix}.{}", self.extension())
    }
}

impl Output {
    fn destination(&self, folder: &Path) -> Result<PathBuf, String> {
        let name = self.name.trim();
        if name.is_empty() || matches!(name, "." | "..") || name.contains('/') {
            return Err("Enter a single filename".into());
        }
        let extension = self.kind.extension();
        let path = Path::new(name);
        let destination = if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
        {
            folder.join(path)
        } else {
            folder.join(format!("{name}.{extension}"))
        };
        Ok(destination)
    }
}
