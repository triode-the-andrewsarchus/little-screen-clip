//! Project I/O shares one cancellable read slot. A portable load is staged
//! with all of its textures and samples before the bench state changes.
use super::super::data::media::{Exchange, Media};
use super::{
    Bench, Photo, Project, ToolExport, Ui,
    bundle::{Inputs, Revision, Snapshot, Workspace},
};
use crate::{BackgroundJobs, tools::file_input::choose_file};
use egui::Context;
use little_clip_core::{file_source::read_file_snapshot, jobs::task::Task};
use std::{
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

const FILE: &str = "optics.lscbench";

pub(super) struct LoadedProject {
    pub project: Project,
    pub inputs: Option<Inputs>,
    pub name: Option<String>,
}

impl LoadedProject {
    fn portable(Snapshot { project, inputs }: Snapshot, name: Option<String>) -> Self {
        Self {
            project,
            inputs: Some(inputs),
            name,
        }
    }

    fn file(ctx: &Context, path: PathBuf, cancel: &AtomicBool) -> Result<Self, String> {
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(ToOwned::to_owned);
        if path
            .extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("lscbench"))
        {
            Ok(Self::portable(Snapshot::file(ctx, &path, cancel)?, name))
        } else {
            let bytes = read_file_snapshot(&path, clip_optics::archive::bundle::MAX_LAYOUT)
                .map_err(|e| e.to_string())?;
            Ok(Self {
                project: Project::decode(&bytes)?,
                inputs: None,
                name,
            })
        }
    }

    pub(super) fn apply(self, b: &mut Bench, photo: &mut Photo) {
        if let Some(inputs) = self.inputs {
            let snapshot = Snapshot {
                project: self.project,
                inputs,
            };
            Workspace {
                snapshot,
                name: self.name,
                undo: Default::default(),
            }
            .swap(b, photo);
        } else {
            b.install(self.project);
            b.files.loaded_name = self.name;
            b.presets.active_preset = None;
        }
    }
}

pub(super) struct Load {
    original: Project,
    inputs: Revision,
    job: Task<Result<Option<Box<LoadedProject>>, String>>,
}

impl Bench {
    fn load_project(
        &mut self,
        photo: &Photo,
        read: impl FnOnce(&AtomicBool) -> Result<Option<LoadedProject>, String> + Send + 'static,
    ) {
        self.files.error = None;
        self.files.pending_replace = None;
        self.files.pending = Some(Load {
            original: self.project.clone(),
            inputs: Inputs::revision(self, photo),
            job: Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
                read(cancel).map(|p| p.map(Box::new))
            }),
        });
    }

    pub(in super::super::super) fn open(
        &mut self,
        ctx: &Context,
        photo: &Photo,
        path: Option<PathBuf>,
    ) {
        let ctx = ctx.clone();
        self.load_project(photo, move |cancel| {
            let path = match path {
                Some(p) => Some(p),
                None => choose_file(
                    &[
                        "--title=Open optical project or layout",
                        "--file-filter=Optical projects and layouts | *.lscbench *.json",
                    ],
                    cancel,
                )?,
            };
            path.map(|p| LoadedProject::file(&ctx, p, cancel))
                .transpose()
        });
    }

    fn paste_project(&mut self, ctx: &Context, photo: &Photo) {
        let ctx = ctx.clone();
        self.load_project(photo, move |cancel| {
            let bytes = Media::Bench.read()?;
            let data = Snapshot::read(&ctx, &mut bytes.as_slice(), bytes.len() as u64, cancel)?;
            Ok(Some(LoadedProject::portable(data, None)))
        });
    }

    pub(in super::super::super) fn poll(&mut self, ctx: &Context, photo: &mut Photo) {
        self.wave.poll_studio(ctx);
        let Some(load) = &self.files.pending else {
            return;
        };
        let Some(result) = load.job.poll() else {
            ctx.request_repaint_after(Duration::from_millis(35));
            return;
        };
        match result.map_err(|e| e.to_string()).and_then(|r| r) {
            Ok(Some(p)) => {
                let changed = self.project != load.original
                    || p.inputs.is_some() && load.inputs != Inputs::revision(self, photo);
                if changed {
                    self.files.pending_replace = Some(p);
                } else {
                    p.apply(self, photo);
                }
            }
            Ok(None) => {}
            Err(e) => self.files.error = Some(e),
        }
        self.files.pending = None;
    }

    pub(super) fn portable_menu(&mut self, ui: &mut Ui, save: &mut ToolExport, photo: &mut Photo) {
        let mut open = false;
        super::super::picker_menu(ui, "Portable…", 326., |ui| {
            open = true;
            ui.strong("Portable optical project");
            ui.label("Save the layout with the inputs used by this view. Reopen with Open… or drop the file here.");
            ui.checkbox(
                &mut self.files.scope.both,
                "Include both ray and wave inputs",
            );
            ui.checkbox(
                &mut self.files.scope.author,
                "Include source-editor photos and maps",
            );
            match Snapshot::selected(self, photo, self.files.scope) {
                Ok(snapshot) => self.offer_project(ui, save, Arc::new(snapshot)),
                Err(message) => {
                    ui.colored_label(ui.visuals().warn_fg_color, message);
                }
            }
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let idle=self.files.pending.is_none();
                if ui.add_enabled(idle,egui::Button::new("Paste project")).clicked() {
                    self.paste_project(ui.ctx(),photo);
                    ui.close();
                }
                if self.files.previous.is_some() && ui.add_enabled(idle,egui::Button::new("Swap back"))
                    .on_hover_text("Swap the layout, undo history and input images with the previous project.")
                    .clicked() && let Some(previous)=self.files.previous.take() {
                        previous.swap(self,photo);
                        self.files.pending_replace=None;
                        ui.close();
                    }
            });
            ui.weak("JSON saves the layout alone. Keep raw analyzer exposures in a separate capture file.");
        });
        if !open {
            self.files.scope = Default::default();
        }
    }

    fn offer_project(&self, ui: &mut Ui, save: &mut ToolExport, snapshot: Arc<Snapshot>) {
        let (inventory, bytes) = snapshot.inputs.inventory();
        ui.separator();
        if inventory.is_empty() {
            ui.label("Layout with built-in or procedural inputs");
        } else {
            ui.strong(format!(
                "Embedded inputs · {:.2} MiB",
                bytes as f64 / 1048576.
            ));
            for label in inventory {
                ui.label(label);
            }
        }
        if bytes > clip_optics::archive::bundle::MAX_BYTES as u64 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Over 1 GiB. Save large inputs separately.",
            );
            return;
        }
        let disk = snapshot.clone();
        let layout = self.files.export_filename();
        let stem = layout.strip_suffix(".json").unwrap_or("optics");
        save.stream_export(ui, FILE, &format!("{stem}.lscbench"), move |out, cancel| {
            disk.write(out, cancel)
        });
        Media::Bench.copy(ui, save, FILE, bytes, move || {
            let mut out = Vec::new();
            out.try_reserve_exact(bytes as usize)
                .map_err(|e| e.to_string())?;
            snapshot.write(&mut out, &false.into())?;
            Ok(out)
        });
    }
}
