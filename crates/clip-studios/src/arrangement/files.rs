use super::{
    Studio,
    input::{Import, Target},
    output::{Destination, Format, Pending},
    rack::Choose,
};
use crate::file_source::FileSource;
use clip_timeline::native;
use clip_ui::buttons::ButtonRole;
use egui::{ComboBox, Ui};
use little_clip_core::{
    BackgroundJobs, CommandRequest,
    jobs::task::{AsyncSlot, Task},
    palette::AppPalette,
};
use std::{
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) struct Files {
    pub folder: PathBuf,
    pub source: Option<FileSource>,
    pub replace: Option<FileSource>,
    pub pending: Option<Pending>,
    pub waiting: Option<Destination>,
    pub dialog: Option<Dialog>,
    import: Option<AsyncSlot<Target, Result<Import, String>>>,
    pub ara: Option<AsyncSlot<u64, Result<clip_timeline::Session, String>>>,
}
#[derive(Clone, Copy)]
pub(super) enum Purpose {
    Save(Format),
    Import(Target),
    Device(Choose),
    Ara(clip_timeline::Id),
}
pub(super) struct Dialog {
    purpose: Purpose,
    path: PathBuf,
    text: String,
    rate: u32,
    selected: bool,
    picker: Option<Task<Result<Option<PathBuf>, String>>>,
    error: Option<String>,
}

impl Files {
    pub fn new(source: Option<FileSource>, directory: Option<PathBuf>) -> Self {
        let folder = directory
            .or_else(|| source.as_ref()?.path().parent().map(Path::to_owned))
            .unwrap_or_else(|| PathBuf::from("."));
        let replace = source.clone().filter(|s| {
            s.path()
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(native::EXT))
        });
        Self {
            source,
            folder,
            replace,
            pending: None,
            waiting: None,
            dialog: None,
            import: None,
            ara: None,
        }
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some()
            || self.import.is_some()
            || self.ara.is_some()
            || self.dialog.as_ref().is_some_and(|d| d.picker.is_some())
    }
}

impl Studio {
    pub(super) fn open_dialog(&mut self, purpose: Purpose) {
        if self.live.recording() {
            self.warning = Some("Stop recording before importing or exporting.".into());
            return;
        }
        let p = self.doc.project();
        let mut path = self.files.folder.clone();
        if let Purpose::Save(format) = purpose {
            let name = self
                .files
                .replace
                .as_ref()
                .or(self.files.source.as_ref())
                .and_then(|s| s.path().file_stem())
                .or_else(|| std::path::Path::new(&p.title).file_stem())
                .unwrap_or_else(|| std::ffi::OsStr::new("Untitled"));
            let mut file = name.to_owned();
            file.push(" - edit.");
            file.push(format.ext());
            path.push(file);
        }
        if let Purpose::Device(device) = purpose {
            path = device.start_path();
        } else if matches!(purpose, Purpose::Ara(_)) {
            path = "/usr/lib/clap".into();
        }
        self.files.dialog = Some(Dialog {
            purpose,
            text: path.to_string_lossy().into_owned(),
            path,
            rate: p.rate,
            selected: false,
            picker: None,
            error: None,
        });
    }
    pub(super) fn save(&mut self) {
        if self.files.pending.is_some() || self.files.waiting.is_some() || self.live.recording() {
            return;
        }
        if let Some(source) = self.files.replace.clone() {
            self.begin_save(Destination {
                path: source.path().to_owned(),
                format: Format::Project,
                replace: Some(source),
                range: None,
                rate: self.doc.project().rate,
            })
        } else {
            self.open_dialog(Purpose::Save(Format::Project))
        }
    }
    fn begin_save(&mut self, dest: Destination) {
        if self.files.pending.is_some() || self.files.waiting.is_some() {
            return;
        }
        if self.rack.pending() {
            self.files.waiting = Some(dest);
            self.status = "Finishing plug-in edit…".into();
            return;
        }
        if let Err(e) = self.doc.finish() {
            self.warning = Some(e);
            return;
        }
        self.files.pending =
            Some(dest.start(self.doc.snapshot(), self.doc.id(), self.runtime.clone()));
        self.status = "Saving…".into();
        self.warning = None;
    }
    pub(super) fn import(&mut self, path: PathBuf, target: Target) {
        self.status = format!("Reading {}…", path.display());
        self.files.import = Some(AsyncSlot::new(
            target,
            Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
                Import::read(&path, cancel)
            }),
        ));
    }

    fn apply_ara(&mut self, path: PathBuf, clip: clip_timeline::Id) {
        let data = self.doc.snapshot();
        self.warning = None;
        self.status = "Rendering ARA region…".into();
        self.files.ara = Some(AsyncSlot::new(
            self.doc.id(),
            Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
                super::bridge::ara::render(&data, clip, &path, cancel)
            }),
        ));
    }
    fn poll_ara(&mut self) {
        let Some((revision, result)) = AsyncSlot::take_ready(&mut self.files.ara) else {
            return;
        };
        self.status.clear();
        match result.map_err(|e| e.to_string()).and_then(|r| r) {
            Err(e) => self.warning = Some(e),
            Ok(_) if self.doc.id() != revision => {
                self.warning = Some("The timeline changed. Run the ARA render again.".into())
            }
            Ok(session) => {
                self.doc.replace(session);
                if let Err(e) = self.doc.finish() {
                    self.warning = Some(e);
                } else {
                    self.status = "ARA render ready. The dry source stays in the project.".into();
                }
            }
        }
    }
    pub(super) fn poll_files(&mut self) {
        self.poll_ara();
        if !self.rack.pending()
            && let Some(dest) = self.files.waiting.take()
        {
            self.begin_save(dest);
        }
        if let Some((target, result)) = AsyncSlot::take_ready(&mut self.files.import) {
            let imported = result
                .map_err(|e| e.to_string())
                .and_then(|v| v)
                .and_then(|input| input.install(self.doc.edit(), target));
            match imported {
                Ok(id) => {
                    self.select_track(id);
                    if let Target::Pad { key, .. } = target {
                        self.open_roll(id);
                        self.roll.focus_key(key);
                        self.pads.reveal(key);
                        self.pads.focused = self
                            .doc
                            .project()
                            .track(id)
                            .and_then(|t| t.sequence.layers.last())
                            .map(|l| l.id);
                    } else {
                        self.view.fit = true;
                        self.open_roll(id);
                    }
                    self.status = "Imported".into();
                    self.warning = None;
                }
                Err(e) => {
                    self.warning = Some(e);
                    self.status.clear();
                }
            }
        }
        if let Some(result) = self.files.pending.as_ref().and_then(|p| p.job.poll()) {
            let pending = self.files.pending.take().unwrap();
            match result.map_err(|e| e.to_string()).and_then(|v| v) {
                Ok(saved) => {
                    self.status = saved.status;
                    if let Some(saved_id) = pending.project_revision {
                        self.doc.saved = saved_id;
                        self.files.folder = saved
                            .source
                            .path()
                            .parent()
                            .unwrap_or(Path::new("."))
                            .to_owned();
                        if self
                            .files
                            .source
                            .as_ref()
                            .is_some_and(|f| f.path() == saved.source.path())
                        {
                            self.files.source = Some(saved.source.clone());
                        }
                        self.files.replace = Some(saved.source);
                    }
                }
                Err(e) => {
                    self.status.clear();
                    self.warning = Some(e);
                }
            }
        }
    }
    pub(super) fn file_dialog(&mut self, ui: &mut Ui, palette: &AppPalette) {
        let Some(mut dialog) = self.files.dialog.take() else {
            return;
        };
        let ctx = ui.ctx().clone();
        let response = egui::Modal::new(ui.make_persistent_id("timeline_file")).show(&ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 70.).clamp(200., 490.));
            dialog.draw(
                ui,
                palette,
                self.selection.is_some(),
                self.doc.project(),
                self.live.unplaced(),
            )
        });
        if response.inner {
            match dialog.purpose {
                Purpose::Save(format) => self.begin_save(Destination {
                    path: dialog.path,
                    format,
                    replace: None,
                    rate: dialog.rate,
                    range: if dialog.selected {
                        self.selection
                    } else {
                        None
                    },
                }),
                Purpose::Import(target) => self.import(dialog.path, target),
                Purpose::Device(target) => self.probe_plugin(dialog.path, target),
                Purpose::Ara(clip) => self.apply_ara(dialog.path, clip),
            }
        } else if !response.should_close() {
            self.files.dialog = Some(dialog);
        }
    }
}

impl Dialog {
    fn draw(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        selection: bool,
        project: &clip_timeline::Project,
        unplaced: bool,
    ) -> bool {
        self.poll();
        let saving = matches!(self.purpose, Purpose::Save(_));
        self.options(ui, selection);
        if saving {
            if unplaced {
                ui.colored_label(ui.visuals().warn_fg_color,"The last take is still in memory. Use I/O to place it before saving to include it.");
            }
            project_notices(ui, project);
        }
        ui.add_space(8.);
        ui.horizontal(|ui| {
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.text)
                        .desired_width((ui.available_width() - 102.).max(110.)),
                )
                .accessible_name("File path")
                .changed()
            {
                self.path = PathBuf::from(&self.text);
            }
            if ui
                .add_enabled(
                    self.picker.is_none(),
                    ButtonRole::Secondary.button("Browse…", palette),
                )
                .clicked()
            {
                self.picker = Some(picker(self.path.clone(), saving, false));
            }
        });
        if matches!(self.purpose, Purpose::Device(_))
            && ui
                .add_enabled(
                    self.picker.is_none(),
                    egui::Button::new("Browse for a bundle folder…"),
                )
                .clicked()
        {
            self.picker = Some(picker(self.path.clone(), false, true));
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        }
        ui.add_space(10.);
        ui.horizontal(|ui| {
            let enabled = self.picker.is_none() && !self.text.is_empty();
            let run = ui
                .add_enabled(
                    enabled,
                    ButtonRole::Primary.button(
                        match self.purpose {
                            Purpose::Device(_) => "Load plug-in",
                            Purpose::Ara(_) => "Render region",
                            Purpose::Save(_) => "Save copy",
                            Purpose::Import(_) => "Import",
                        },
                        palette,
                    ),
                )
                .clicked();
            if ui
                .add(ButtonRole::Secondary.button("Cancel", palette))
                .clicked()
            {
                ui.close();
            }
            run
        })
        .inner
    }
    fn options(&mut self, ui: &mut Ui, selection: bool) {
        ui.heading(match self.purpose {
            Purpose::Save(_) => "Save a new file",
            Purpose::Import(_) => "Import into timeline",
            Purpose::Device(d) if d.windows => "Windows plug-in · yabridge",
            Purpose::Device(_) => "Linux plug-in",
            Purpose::Ara(_) => "ARA2 · Offline region",
        });
        ui.add_space(8.);
        if let Purpose::Save(format) = &mut self.purpose {
            let before = *format;
            ComboBox::from_label("Format")
                .selected_text(format.name())
                .show_ui(ui, |ui| {
                    for f in Format::CHOICES {
                        ui.selectable_value(format, f, f.name());
                    }
                });
            if before != *format {
                self.path.set_extension(format.ext());
                self.text = self.path.to_string_lossy().into_owned();
            }
            output_settings(ui, *format, &mut self.rate, &mut self.selected, selection);
        } else if let Purpose::Ara(_) = self.purpose {
            ui.label("Choose a Linux ARA2 .clap file. The isolated worker gets the full mono or stereo source and returns the selected range.");
            ui.small("Constant tempo, up to 64 MiB. Save as a timeline project to retain the original and the ARA document.");
        } else if let Purpose::Device(device) = self.purpose {
            ui.label(device.help());
            ui.small("Runs the selected code in isolated workers. Reconnect it explicitly after reopening the project.");
        } else if let Purpose::Import(Target::Pad { key, .. }) = self.purpose {
            ui.label(format!(
                "Choose audio to layer on key {key}. Existing samples stay in place."
            ));
        } else {
            ui.label("Choose audio, MIDI or a Scala tuning (.scl). The source stays unchanged.");
        }
    }
    fn poll(&mut self) {
        if let Some(result) = self.picker.as_ref().and_then(Task::poll) {
            self.picker = None;
            match result.map_err(|e| e.to_string()).and_then(|v| v) {
                Ok(Some(path)) => {
                    self.text = path.to_string_lossy().into_owned();
                    self.path = path;
                    self.error = None;
                }
                Ok(None) => (),
                Err(e) => self.error = Some(e),
            }
        }
    }
}
pub(super) fn project_notices(ui: &mut Ui, project: &clip_timeline::Project) {
    if project.warnings.is_empty() && project.offline_effects.is_empty() {
        return;
    }
    ui.separator();
    ui.colored_label(
        ui.visuals().warn_fg_color,
        "Source notices · Keep the original",
    );
    egui::ScrollArea::vertical()
        .max_height(96.)
        .id_salt("source_notices")
        .show(ui, |ui| {
            for warning in &project.warnings {
                ui.label(warning);
            }
            for effect in &project.offline_effects {
                ui.small(format!("Bypassed    {effect}"));
            }
        });
}

fn output_settings(
    ui: &mut Ui,
    format: Format,
    rate: &mut u32,
    selected: &mut bool,
    selection: bool,
) {
    match format {
        Format::Project => {
            ui.label("Portable project with audio, notes, automation and device settings. Plug-ins start offline when reopened.");
        }
        Format::Audacity(version) => {
            ui.label(
                "Editable Audacity copy. Compatible volume automation becomes clip envelopes.",
            );
            ui.small(if version==3 {
                "Audacity 3 moves and stretches every region on future tempo changes."
            } else {
                "Audacity 4 moves all regions with the beat. Only regions set to Stretch change speed."
            });
        }
        Format::Midi => {
            ui.label("Tempo, markers and note performance. Multiple MPE parts need a player that honors MIDI ports. Audio and effects stay in the project.");
        }
        Format::Wav(depth) => {
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(rate)
                        .range(8000..=384000)
                        .suffix(" Hz"),
                );
                if selection {
                    ui.checkbox(selected, "Only time selection");
                }
            });
            ui.label(if depth == clip_timeline::wave::Depth::Float32 {
                "Stereo mix. Float preserves values above full scale."
            } else {
                "Stereo mix. Dither is applied once at integer conversion."
            });
        }
    }
}

fn picker(start: PathBuf, save: bool, folder: bool) -> Task<Result<Option<PathBuf>, String>> {
    Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
        let mut arg = std::ffi::OsString::from("--filename=");
        arg.push(&start);
        if !save && start.is_dir() {
            arg.push("/");
        }
        let mut req = CommandRequest::new("zenity")
            .arg("--file-selection")
            .arg(arg)
            .timeout(Duration::from_secs(900))
            .own_process_group()
            .max_output_bytes(32768);
        if save {
            req = req.arg("--save");
        } else if folder {
            req = req.arg("--directory");
        }
        let mut out = req
            .run_cancellable(cancel)
            .map_err(|e| format!("Enter a path or install Zenity to browse. {e}"))?;
        if out.status.code() == Some(1) {
            return Ok(None);
        }
        if !out.status.success() || out.stdout_truncated {
            return Err("File picker failed. Enter the path directly.".into());
        }
        if out.stdout.last() == Some(&b'\n') {
            out.stdout.pop();
        }
        Ok((!out.stdout.is_empty())
            .then(|| PathBuf::from(std::ffi::OsString::from_vec(out.stdout))))
    })
}
