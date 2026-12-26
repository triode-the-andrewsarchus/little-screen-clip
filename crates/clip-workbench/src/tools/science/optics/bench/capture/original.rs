//! A single camera file retains native radiometry without allocating a
//! full Stokes map. Only the reduced comparison textures go through sRGB.
use super::{
    super::{Bench, Emission, Part, data::Import, plate::RGB, preview, sampling::Exposure},
    Capture, Native, ResultImage, Shot, decode_exposure, texture,
};
use egui::{Context, TextureHandle, Ui};
use image::{Rgba, RgbaImage};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(in super::super) const LIMIT: usize = 768 * 1024 * 1024;
pub(in super::super) const TITLE: &str = "Open original / RAW…";

pub(in super::super) fn high_precision(path: &Path) -> bool {
    little_clip_core::raw_image::is_raw_image_path(path)
        || path.extension().is_some_and(|suffix| {
            ["tif", "tiff", "exr", "hdr"]
                .iter()
                .any(|ext| suffix.eq_ignore_ascii_case(ext))
        })
}

pub(in super::super) fn decoder(
    ctx: Context,
) -> impl FnOnce(&Path, &[u8], &AtomicBool) -> Result<Arc<Shot>, String> {
    move |path, bytes, cancel| {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let shot = decode_exposure(&ctx, name, bytes, false, cancel)?;
        shot.check_light(cancel)?;
        Ok(shot)
    }
}

impl Shot {
    pub(super) fn check_light(&self, cancel: &AtomicBool) -> Result<(), String> {
        if let Native::Float(pixels) = &self.native {
            for row in pixels.rows() {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                if row
                    .into_iter()
                    .any(|p| p.0.iter().any(|v| !v.is_finite() || *v < 0.))
                {
                    return Err("An optical photograph requires finite, nonnegative intensities. Use a complex field for signed amplitudes.".into());
                }
            }
        }
        Ok(())
    }

    pub(in super::super) fn from_project(
        ctx: &Context,
        native: Native,
        cancel: &AtomicBool,
    ) -> Result<Arc<Self>, String> {
        let shot = Self::prepare(
            ctx,
            "Embedded photograph".into(),
            native,
            super::input::Recording::Camera,
            cancel,
        )?;
        shot.check_light(cancel)?;
        Ok(shot)
    }
}

#[derive(Clone)]
pub(in super::super) enum Active {
    Map(ResultImage),
    Original(Original),
}

#[derive(Clone)]
struct Display {
    image: Arc<RgbaImage>,
    texture: TextureHandle,
}

#[derive(Clone)]
pub(in super::super) struct Original {
    pub exposure: Exposure,
    display: Vec<Display>,
    pub(super) title: &'static str,
}

impl Original {
    pub(in super::super) fn prepare(ctx: &Context, shot: Arc<Shot>) -> Self {
        let linear = shot.is_float();
        let display = [false, true]
            .into_iter()
            .take(if linear { 1 } else { 2 })
            .map(|flag| {
                let img = shot.light(flag);
                let image = RgbaImage::from_fn(img.width(), img.height(), |x, y| {
                    let [r, g, b] = img[(x, y)].0.map(egui::ecolor::gamma_u8_from_linear_f32);
                    Rgba([r, g, b, 255])
                });
                Display {
                    texture: texture(ctx, &image),
                    image: Arc::new(image),
                }
            })
            .collect();
        Self {
            exposure: Exposure { shot, linear },
            display,
            title: "Original",
        }
    }

    fn open(ctx: Context) -> impl FnOnce(&Path, &[u8], &AtomicBool) -> Result<Self, String> {
        move |path, bytes, cancel| {
            let shot = decoder(ctx.clone())(path, bytes, cancel)?;
            Ok(Self::prepare(&ctx, shot))
        }
    }

    pub(in super::super) fn source(&self) -> preview::Source<'_> {
        let selected = self.exposure.linear && !self.exposure.shot.is_float();
        let view = &self.display[usize::from(selected)];
        preview::Source {
            original: &view.texture,
            angular: None,
            full: &view.image,
            small: &view.image,
            map: None,
            small_map: None,
            exposure: Some(&self.exposure),
        }
    }

    fn controls(&mut self, ui: &mut Ui, height: Option<f64>) -> Option<f64> {
        let shot = &self.exposure.shot;
        let [w, h] = shot.size;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} · {w} × {h} · {}", self.title, shot.native.encoding()))
                .on_hover_text(format!("{}\nAlpha ignored. Linear intensity reaches the plate before display exposure.", shot.name));
            if !shot.is_float() {
                ui.selectable_value(&mut self.exposure.linear, false, "sRGB");
                ui.selectable_value(&mut self.exposure.linear, true, "Linear");
            }
            let span = height.map(|value| value * f64::from(w.max(h)) / f64::from(h));
            let valid = span.filter(|s| (0.001..=1000.).contains(s));
            let button = ui.add_enabled(valid.is_some(), egui::Button::new("Open in 4f"))
                .on_disabled_hover_text("Enable a photo emitter and set its long edge between 1 µm and 1 m.")
                .on_hover_text("Use the original pixels and physical size as independent unpolarized emitters in the ideal 4f relay. Keep the mask.");
            if button.clicked() { valid } else { None }
        }).inner
    }
}

impl Capture {
    pub(in super::super) fn original_button(&mut self, ui: &mut Ui) {
        self.original
            .button(ui, TITLE, LIMIT, Original::open(ui.ctx().clone()));
    }

    pub(in super::super) fn drop_original(&mut self, ctx: &Context, path: &Path) -> bool {
        if !high_precision(path) {
            return false;
        }
        self.original.start(
            Some(path.to_owned()),
            TITLE,
            LIMIT,
            Original::open(ctx.clone()),
        );
        true
    }

    pub(in super::super) fn keep_rgb_source(&mut self) {
        if !matches!(self.active, Some(Active::Original(_))) {
            self.single();
        }
    }

    pub(super) fn opening(&mut self, ui: &mut Ui) {
        if self.original.busy() {
            ui.spinner();
            if ui.button("Cancel original").clicked() {
                self.original = Import::default();
            }
        } else if let Some(msg) = &self.original.error {
            ui.colored_label(ui.visuals().warn_fg_color, msg);
            if ui.button("Dismiss").clicked() {
                self.original.error = None;
            }
        }
    }
}

impl Bench {
    pub(in super::super) fn apply_bracket(&mut self, photo: Original) {
        if !self.project.photo() {
            self.set_source(Emission::Photo);
        }
        if self.project.photo() {
            self.capture.original = Import::default();
            self.capture.active = Some(Active::Original(photo));
            self.project.imaging.active = true;
            self.project.wave.active = false;
            self.preview.clear();
            self.capture.bracket.leave();
        } else {
            self.capture.bracket.apply_error(
                "Make room for a photo emitter on the bench, then apply the bracket again.".into(),
            );
        }
    }

    pub(in super::super) fn poll_original(&mut self, ctx: &Context) {
        if let Some(photo) = self.capture.original.poll(ctx) {
            if !self.project.photo() {
                self.set_source(Emission::Photo);
            }
            if !self.project.photo() {
                self.capture.original.error =
                    Some("Make room for a photo source on the bench and reopen the file.".into());
                return;
            }
            self.capture.active = Some(Active::Original(photo));
        }
    }

    pub(in super::super) fn photographic_input(&mut self, ui: &mut Ui) -> bool {
        let Some(source) = &mut self.capture.active else {
            return false;
        };
        match source {
            Active::Map(plane) => {
                let [w, h] = plane.map.size;
                ui.horizontal_wrapped(|ui| {
                    if let Some(field) = &plane.angular {
                        ui.strong(format!("Light field · {} views", field.frames().len()));
                    } else {
                        ui.strong(plane.map.source_name());
                    }
                    ui.weak(format!(
                        "{w} × {h} · Any additional retardance is simulated"
                    ));
                });
            }
            Active::Original(original) => {
                let height = Part::active_photo(&self.project.scene).map(|part| 2. * part.half);
                let Some(span) = original.controls(ui, height) else {
                    return true;
                };
                let nm = [self.project.nm];
                let lines = if self.project.rgb { &RGB[..] } else { &nm };
                self.wave.receive_picture(
                    &mut self.project,
                    original.exposure.clone(),
                    span,
                    lines,
                );
                self.detached = false;
                self.preview.clear();
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};
    use image::{ImageBuffer, ImageFormat, Rgb, Rgb32FImage};
    use std::io::Cursor;

    #[test]
    fn a_portrait_keeps_neighboring_16_bit_values_and_long_edge_when_sent_to_the_relay() {
        let mut bytes = Cursor::new(Vec::new());
        ImageBuffer::from_fn(51, 700, |x, _| Rgb([30000 + x as u16; 3]))
            .write_to(&mut bytes, ImageFormat::Tiff)
            .unwrap();
        let mut bench = Bench::default();
        bench.project.scene[0].half = 11.25;
        let mut h = Harness::builder()
            .with_size(egui::vec2(740., 160.))
            .build_ui_state(
                |ui, b: &mut Bench| {
                    if b.capture.active.is_none() {
                        let original = Original::open(ui.ctx().clone())(
                            Path::new("portrait.tiff"),
                            bytes.get_ref(),
                            &false.into(),
                        )
                        .unwrap();
                        b.capture.active = Some(Active::Original(original));
                    }
                    b.photographic_input(ui);
                },
                bench,
            );
        let image = h.state().capture.source().unwrap();
        let key = image.original.id();
        assert_eq!(image.full.height(), 640);
        assert_eq!(image.radiance().size(), [51, 700]);
        assert!(image.radiance().rgb(0, 699, false)[0] < 0.2);
        h.get_by_label("Linear").click();
        h.run_steps(2);
        let image = h.state().capture.source().unwrap();
        assert_ne!(key, image.original.id());
        for k in [0, 1, 50] {
            let sample = image.radiance().rgb(k, 699, false);
            assert_eq!(sample, [(30000. + k as f32) / 65535.; 3]);
        }
        h.get_by_label("Open in 4f").click();
        h.run_steps(2);
        let s = &h.state().project.wave;
        assert!(s.active);
        assert_eq!(s.width_mm, 22.5);
        let settings = serde_json::to_value(s).unwrap();
        assert_eq!(settings["precision"], "Linear");
        assert_eq!(settings["input"], "Emitter");
        assert!(!settings.to_string().contains("portrait.tiff"));
    }

    #[test]
    fn physical_rgb_light_keeps_hdr_and_rejects_nonfinite_or_signed_brightness() {
        let ctx = Context::default();
        let open = |value| {
            let image = Rgb32FImage::from_pixel(7, 4, Rgb([value; 3]));
            let bytes = super::super::super::data::tiff(&image).unwrap();
            Original::open(ctx.clone())(Path::new("scene.tif"), &bytes, &false.into())
        };
        let source = open(4.625).unwrap();
        let photo = source.source();
        assert_eq!(photo.radiance().rgb(4, 3, false), [4.625; 3]);
        assert!(photo.exposure.unwrap().linear);
        for invalid in [f32::NAN, f32::INFINITY, -1.] {
            assert!(open(invalid).is_err());
        }
        assert!(high_precision(Path::new("source.TIFF")));
        assert!(high_precision(Path::new("scene.EXR")));
        assert!(high_precision(Path::new("chart.NEF")));
        assert!(!high_precision(Path::new("cutout.png")));
    }
}
