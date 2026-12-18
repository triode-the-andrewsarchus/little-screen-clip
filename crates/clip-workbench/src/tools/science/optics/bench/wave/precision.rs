//! An explicit high-precision photographic input using the same oriented,
//! linear camera data and transfer-function choices as polarimetry.
use super::{
    super::{
        capture::{Shot, decode_exposure},
        data::Import,
    },
    *,
};
use std::{path::Path, sync::atomic::AtomicBool};

const LIMIT: usize = 768 * 1024 * 1024;
const TITLE: &str = "Open original / RAW…";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Encoding {
    #[default]
    Shared,
    Srgb,
    Linear,
}

impl Encoding {
    pub fn active(self) -> bool {
        self != Self::Shared
    }
    pub fn linear(self) -> bool {
        self == Self::Linear
    }
}

#[derive(Default)]
pub(super) struct Source {
    import: Import<Arc<Shot>>,
    pub shot: Option<Arc<Shot>>,
}

fn decoder(
    ctx: egui::Context,
) -> impl FnOnce(&Path, &[u8], &AtomicBool) -> Result<Arc<Shot>, String> {
    move |path, bytes, cancel| {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        decode_exposure(&ctx, name, bytes, false, cancel)
    }
}

impl Source {
    pub fn poll(&mut self, ui: &Ui, s: &mut Settings) {
        if let Some(shot) = self.import.poll(ui.ctx()) {
            self.shot = Some(shot);
            if !s.input.photo() {
                s.input = Input::Emitter;
                s.patch = None;
            }
            if !s.precision.active() {
                s.precision = Encoding::Srgb;
            }
        }
    }

    pub fn controls(
        &mut self,
        ui: &mut Ui,
        s: &mut Settings,
        photo: &mut ImageInput,
        item: Option<&crate::ClipItem>,
    ) {
        if self.shot.is_some() || s.precision.active() {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut s.precision, Encoding::Shared, "Shared photo");
                if ui
                    .selectable_label(s.precision.active(), "Original file")
                    .clicked()
                    && !s.precision.active()
                {
                    s.precision = Encoding::Srgb;
                }
            });
        }
        if !s.precision.active() {
            photo.show(ui, item);
        } else if let Some(shot) = &self.shot {
            let [w, h] = shot.size;
            ui.label(&shot.name);
            ui.label(format!("{w} × {h} · {}", shot.native.encoding()));
            if shot.is_float() {
                ui.weak("Linear RGB. Detector values above white are retained.");
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Integer RGB");
                    ui.selectable_value(&mut s.precision, Encoding::Srgb, "sRGB");
                    ui.selectable_value(&mut s.precision, Encoding::Linear, "Linear");
                });
            }
            ui.weak(
                "Preview uses linear averages. Render reads the original pixels. Alpha is ignored.",
            );
        } else {
            ui.weak("Choose the original image for this session.");
        }
        self.import
            .button(ui, TITLE, LIMIT, decoder(ui.ctx().clone()));
        ui.weak("Up to 48 MP · 8/16-bit, float TIFF, EXR or linear RAW development.");
    }
}

impl Lab {
    pub(in super::super) fn drop_exposure(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        s: &Settings,
    ) -> bool {
        let special = little_clip_core::raw_image::is_raw_image_path(path)
            || path.extension().is_some_and(|suffix| {
                ["tif", "tiff", "exr", "hdr"]
                    .iter()
                    .any(|ext| suffix.eq_ignore_ascii_case(ext))
            });
        if !special && !(s.input.photo() && s.precision.active()) {
            return false;
        }
        self.precision
            .import
            .start(Some(path.to_owned()), TITLE, LIMIT, decoder(ctx.clone()));
        self.panel = Pane::Light;
        true
    }
}
