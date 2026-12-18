//! File and clipboard handoff for editable analyzer stacks. The session
//! archive stores oriented sample planes. Registration and fit diagnostics
//! are recomputed on load, never trusted from a previous reconstruction.
use super::{
    super::data::media::{Exchange, Media},
    Capture, Native, Options, Request, Shot, Shots, ToolExport, Ui,
    input::Recording,
};
use clip_optics::polarimetry::capture::{self as format, Encoding, Exposure, Manifest, Pixels};
use egui::Context;
use little_clip_core::file_source::ReadCheck;
use std::{
    borrow::Cow,
    io::{Read, Write},
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

const FILE: &str = "polarization.lsccapture";

impl Native {
    pub(in super::super) fn storage(&self) -> Encoding {
        match self {
            Native::Byte(_) => Encoding::Rgb8,
            Native::Word(_) => Encoding::Rgb16,
            Native::Float(_) => Encoding::Rgb32F,
        }
    }
    pub(in super::super) fn samples(&self) -> Pixels<'_> {
        match self {
            Self::Byte(img) => Pixels::Byte(Cow::Borrowed(img.as_raw())),
            Self::Word(img) => Pixels::Word(Cow::Borrowed(img.as_raw())),
            Self::Float(img) => Pixels::Float(Cow::Borrowed(img.as_raw())),
        }
    }
    pub(in super::super) fn unpack(
        [w, h]: [u32; 2],
        pixels: Pixels<'static>,
    ) -> Result<Self, String> {
        match pixels {
            Pixels::Byte(v) => image::ImageBuffer::from_raw(w, h, v.into_owned()).map(Self::Byte),
            Pixels::Word(v) => image::ImageBuffer::from_raw(w, h, v.into_owned()).map(Self::Word),
            Pixels::Float(v) => image::ImageBuffer::from_raw(w, h, v.into_owned())
                .map(|img| Self::Float(Arc::new(img))),
        }
        .ok_or_else(|| "Capture frame and sample count disagree.".into())
    }
}

#[derive(Clone)]
pub(super) struct Session {
    pub shots: Shots,
    pub options: Options,
}

impl Session {
    fn snapshot(c: &Capture) -> Self {
        let slots = (0..c.options.count).map(|i| {
            if c.settings_only {
                None
            } else {
                c.shots.get(i).cloned().flatten()
            }
        });
        Self {
            options: c.options,
            shots: slots.collect(),
        }
    }

    fn info(&self) -> Manifest {
        let exposures = self
            .shots
            .iter()
            .map(|s| {
                s.as_ref().map(|shot| Exposure {
                    name: shot.name.clone(),
                    size: shot.size,
                    encoding: shot.native.storage(),
                    demo: matches!(shot.recording, Recording::Sample),
                    simulated: matches!(shot.recording, Recording::Virtual(_)),
                })
            })
            .collect();
        Manifest {
            options: self.options,
            exposures,
        }
    }

    fn write(&self, out: &mut impl Write, cancel: &AtomicBool) -> Result<(), String> {
        format::encode(out, &self.info(), cancel, |index| {
            self.shots[index].as_ref().map(|s| s.native.samples())
        })
    }

    fn read(
        ctx: &Context,
        input: &mut impl Read,
        len: u64,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let mut shots = vec![None; clip_optics::polarimetry::MAX_EXPOSURES];
        let manifest = format::decode(input, len, cancel, |index, frame, data| {
            let native = Native::unpack(frame.size, data)?;
            shots[index] = Some(Shot::prepare(
                ctx,
                frame.name.clone(),
                native,
                if frame.simulated {
                    Recording::Virtual(None)
                } else if frame.demo {
                    Recording::Sample
                } else {
                    Recording::Camera
                },
                cancel,
            )?);
            Ok(())
        })?;
        shots.truncate(manifest.options.count);
        Ok(Self {
            shots,
            options: manifest.options,
        })
    }

    pub fn file(ctx: &Context, path: &Path, cancel: &AtomicBool) -> Result<Self, String> {
        let (mut file, identity) = ReadCheck::default().open(path, None, cancel)?;
        let len = file.metadata().map_err(|e| e.to_string())?.len();
        let loaded = Self::read(ctx, &mut file, len, cancel)?;
        identity.check_file(&file)?;
        identity.check()?;
        Ok(loaded)
    }

    pub fn paste(ctx: &Context, cancel: &AtomicBool) -> Result<Self, String> {
        let bytes = Media::Capture.read()?;
        Self::read(ctx, &mut bytes.as_slice(), bytes.len() as u64, cancel)
    }

    /// A settings-only file borrows the receiving stack. Preserve
    /// inactive slots too, just as an in-editor count change would.
    pub fn apply(mut self, old: Shots) -> (Shots, Options) {
        if self.shots.iter().all(Option::is_none) {
            self.shots = old;
            if self.shots.len() < self.options.count {
                self.shots.resize(self.options.count, None);
            }
        }
        (self.shots, self.options)
    }
}

impl Capture {
    pub(super) fn sessions(&mut self, ui: &mut Ui, save: &mut ToolExport) {
        ui.collapsing("Capture file", |ui| {
            ui.horizontal_wrapped(|ui| {
                let chooser = clip_studios::ui_ext::is_zenity_available();
                let open = egui::Button::new("Open capture…");
                if ui
                    .add_enabled(chooser || !self.path.trim().is_empty(), open)
                    .on_disabled_hover_text("Enter the capture path below or drop the file here.")
                    .clicked()
                {
                    let path = (!chooser).then(|| self.path.trim().into());
                    self.start(ui.ctx(), Request::Session(path));
                }
                if ui.button("Paste capture").clicked() {
                    self.start(ui.ctx(), Request::PasteSession);
                }
            });
            ui.checkbox(&mut self.settings_only, "Save settings only");
            let session = Session::snapshot(self);
            let count = session.shots.iter().flatten().count();
            let length = match session.info().length() {
                Ok(n) => n,
                Err(e) => {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                    return;
                }
            };
            let name = if count == 0 {
                ui.weak("Calibration and alignment only. Opening keeps the loaded pictures.");
                "calibration.lsccapture"
            } else {
                ui.weak(format!(
                    "{count} exposures · {:.1} MiB · active slots and calibration",
                    length as f64 / 1048576.
                ));
                ui.weak("Opening a stack with pictures replaces the loaded exposures.");
                FILE
            };
            let disk = session.clone();
            save.stream_export(ui, FILE, name, move |out, cancel| disk.write(out, cancel));
            Media::Capture.copy(ui, save, FILE, length, move || {
                let mut bytes = Vec::new();
                bytes
                    .try_reserve_exact(length as usize)
                    .map_err(|e| e.to_string())?;
                session.write(&mut bytes, &false.into())?;
                Ok(bytes)
            });
            if count != 0 {
                ui.weak("RAW inputs keep developed RGB. Retain the originals to redevelop.");
            }
        });
        save.export_status(ui, &[FILE]);
    }
}

#[cfg(test)]
mod tests;
