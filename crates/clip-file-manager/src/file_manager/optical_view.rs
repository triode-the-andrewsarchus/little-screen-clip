//! Read-only inspection of portable optical data. Loading, nearest-sample
//! decoding and rasterization run on the regular Files viewer worker.
//! Copying preserves the validated archive, including phase and provenance.
mod capture;
mod project;
mod raster;
use super::preview_copy::Copies;
use crate::{file_source::ReadCheck, shell::StudioShell};
use clip_optics::archive::{MaskFile, Media, Samples};
use egui::{Color32, Rect, Sense, TextureHandle, TextureOptions, Ui, vec2};
use little_clip_core::{clipboard::copy_bytes_to_system_clipboard, palette::AppPalette};
use raster::{Pixel, Raster};
use std::{
    io::{Cursor, Read, Seek},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) fn media(path: &Path) -> Option<Media> {
    Media::for_extension(path.extension()?.to_str()?)
}

struct Thumb {
    image: egui::ColorImage,
    texture: Option<TextureHandle>,
}

impl Thumb {
    fn show(&mut self, ui: &Ui, rect: Rect) {
        let handle = self.texture.get_or_insert_with(|| {
            ui.ctx()
                .load_texture("Optical input", self.image.clone(), TextureOptions::LINEAR)
        });
        let size = handle.resolution_vec2();
        let dst = Rect::from_center_size(rect.center(), size * (rect.size() / size).min_elem());
        ui.painter_at(rect).image(
            handle.id(),
            dst,
            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
            Color32::WHITE,
        );
    }
}

enum Preview {
    Field(Box<Raster>),
    Capture(Box<capture::Contact>),
    Input(Thumb),
    Description,
}

pub(super) struct Viewer {
    kind: Media,
    raw: Option<Arc<Vec<u8>>>,
    pub(super) title: String,
    description: String,
    preview: Preview,
    texture: Option<TextureHandle>,
    page: usize,
    sample: Option<usize>,
    band: Option<usize>,
}

/// Keep an exact copy only when it can be pasted. Otherwise leave the held
/// file at the start for sparse row reads. Both paths use one source identity.
fn snapshot(
    file: &mut impl Read,
    length: u64,
    kind: Media,
    cancel: &AtomicBool,
) -> Result<Option<Arc<Vec<u8>>>, String> {
    if length > kind.details().2 as u64 {
        return Ok(None);
    }
    let mut data = Vec::new();
    data.try_reserve_exact(length as usize)
        .map_err(|e| e.to_string())?;
    data.resize(length as usize, 0);
    for strip in data.chunks_mut(1 << 20) {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled optical preview.".into());
        }
        file.read_exact(strip).map_err(|e| e.to_string())?;
    }
    Ok(Some(Arc::new(data)))
}

/// A sparse preview has not visited every sample. The worker verifies
/// complete data before taking the desktop selection. Mask loading has
/// already validated the full, immutable drawing and its raster.
fn copy_native(kind: Media, bytes: &[u8], cancel: &AtomicBool) -> Result<String, String> {
    match kind {
        Media::Mask => (),
        Media::Capture => capture::validate_copy(bytes, cancel)?,
        Media::Bench => project::validate_copy(bytes, cancel)?,
        Media::Field | Media::LightField | Media::Stokes => Raster::validate_copy(bytes, cancel)?,
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled optical copy.".into());
    }
    let (name, mime, _) = kind.details();
    copy_bytes_to_system_clipboard(bytes, mime).map_err(|e| e.to_string())?;
    Ok(format!("Copied optical {name} · {} bytes", bytes.len()))
}

impl Viewer {
    /// Keep only the first display plane or exposure for document previews.
    pub(super) fn into_preview(self) -> (String, Option<egui::ColorImage>) {
        let image = match self.preview {
            Preview::Field(raster) => raster.pages.into_iter().next().map(|p| p.image),
            Preview::Capture(capture) => {
                capture.frames.into_iter().flatten().next().map(|t| t.image)
            }
            Preview::Input(thumb) => Some(thumb.image),
            Preview::Description => None,
        };
        (self.description, image)
    }
    pub fn load(path: &Path, kind: Media, cancel: &AtomicBool) -> Result<Self, String> {
        let (mut file, identity) = ReadCheck::default().open(path, None, cancel)?;
        let length = file.metadata().map_err(|e| e.to_string())?.len();
        let raw = snapshot(&mut file, length, kind, cancel)?;
        let (description, preview) = match (kind, &raw) {
            (Media::Mask, bytes) => Self::drawing(
                bytes.as_deref().ok_or("Optical mask exceeds 66 MiB.")?,
                cancel,
            )?,
            (_, Some(bytes)) => {
                Self::read(&mut Cursor::new(bytes.as_slice()), length, kind, cancel)?
            }
            (_, None) => Self::read(&mut file, length, kind, cancel)?,
        };
        identity.check_file(&file)?;
        let title = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        Ok(Self {
            kind,
            raw,
            title,
            description,
            preview,
            texture: None,
            page: 0,
            sample: None,
            band: None,
        })
    }

    fn read(
        input: &mut (impl Read + Seek),
        length: u64,
        kind: Media,
        cancel: &AtomicBool,
    ) -> Result<(String, Preview), String> {
        if kind == Media::Bench {
            project::view(input, length)
        } else if kind == Media::Capture {
            let contact = capture::Contact::read(input, length, cancel)?;
            Ok((contact.description(), Preview::Capture(Box::new(contact))))
        } else {
            let raster = Raster::read(input, length, kind, cancel)?;
            Ok((Self::describe(&raster), Preview::Field(Box::new(raster))))
        }
    }

    fn drawing(bytes: &[u8], cancel: &AtomicBool) -> Result<(String, Preview), String> {
        let (file, rgba) = MaskFile::read(bytes, cancel)?;
        let doc = &file.drawing;
        let mask = &doc.mask;
        let mut description = format!(
            "{} · center ({:+.4}, {:+.4}) mm · radius {:.4} mm · {} drawings",
            mask.preset.name(),
            mask.center_mm[0],
            mask.center_mm[1],
            mask.radius_mm,
            mask.strokes.len()
        );
        if let Some(pupil) = doc.pupil {
            description.push_str(&format!(
                " · {:?} axes · {:?} · {:.1} nm delay",
                pupil.pattern.orientation, pupil.action, pupil.delay_nm
            ));
        }
        if let Some(image) = file.image {
            let [w, h] = image.size;
            description.push_str(&format!(" · {w} × {h} {:?}", image.mode));
            if let Some(plate) = image.plate {
                description.push_str(&format!(
                    " · {:.4} mm at {:.1}°",
                    plate.span_mm, plate.angle_deg
                ));
            } else {
                description.push_str(" · stretched to fit");
            }
            if image.mode == clip_optics::mask::plate::ImageMask::Delay {
                description.push_str(&format!(" · white OPD {:.1} nm", image.delay_nm));
            }
        }
        if mask.preset.adaptive() {
            description.push_str(
                " · Needs an input spectrum. Open with a coherent object in the 4f processor.",
            );
            return Ok((description, Preview::Description));
        }
        description.push_str(" · Reference illumination at 550 nm");
        if doc.pupil.is_some() {
            description.push_str(" · Transmitted field for linear +45° input");
        }
        Ok((
            description,
            Preview::Field(Box::new(Raster::mask(&file, rgba, cancel)?)),
        ))
    }

    fn describe(r: &Raster) -> String {
        let h = &r.header;
        let mut description = format!("{} · {:?} · {} × {}", h.plane, h.origin, h.width, h.height);
        if let Some(a) = h.array {
            let [cols, rows] = a.count;
            let [x, y] = a.position(rows / 2 * cols + cols / 2);
            let coords = match a.plane {
                clip_optics::lightfield::Plane::Pupil { distance_mm } => {
                    format!("({x:.3}, {y:.3}) mm at z = {distance_mm:.3} mm")
                }
                clip_optics::lightfield::Plane::Slopes => format!("slopes ({x:.4}, {y:.4})"),
            };
            description.push_str(&format!(" · {cols} × {rows} views · showing {coords}"));
            if h.samples == Samples::RadianceRgb32 {
                description.push_str(" · RGB, assumed unpolarized");
            }
        }
        if let Some(dx) = h.pitch_mm {
            description.push_str(&format!(" · {:.5} µm/px", dx * 1e3));
        }
        if let Some(sim) = h.simulation {
            let [r, g, b] = sim.wavelengths_nm;
            if sim.rgb {
                description.push_str(&format!(" · {r:.1}, {g:.1}, {b:.1} nm"));
            }
            if let Some(origin) = sim.source {
                description.push_str(&format!(" · source {origin:?}"));
            }
        }
        if let Some(nm) = h.wavelength_nm {
            description.push_str(&format!(" · {nm:.2} nm"));
        }
        description
    }

    fn copy(&self, ui: &mut Ui, copies: &mut Copies) {
        let Some(raw) = &self.raw else {
            ui.weak("Above the clipboard limit. Drag the file to the optical bench.");
            return;
        };
        let kind = self.kind;
        let button = egui::Button::new(format!("Copy {}", kind.details().0));
        if ui.add_enabled(!copies.busy(),button)
            .on_hover_text("Paste the original data into another optical bench with the matching Paste button.")
            .clicked() {
            let bytes=raw.clone();
            copies.start(ui.ctx(), move|cancel|copy_native(kind,&bytes,cancel));
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, close: &mut bool, palette: &AppPalette, copies: &mut Copies) {
        let mut header = StudioShell::new(&self.title, crate::icons::Icon::Camera, palette, close)
            .with_badge(format!("Optical {}", self.kind.details().0), None);
        header.render_header(ui, |_| {});
        ui.label(&self.description);
        ui.horizontal_wrapped(|ui| {
            self.copy(ui, copies);
            if let Preview::Field(r) = &self.preview {
                for (i, p) in r.pages.iter().enumerate() {
                    if ui.selectable_value(&mut self.page, i, p.name).changed() {
                        self.texture = None;
                    }
                }
                if ui
                    .button("Copy image")
                    .on_hover_text("Copy this RGB preview only")
                    .clicked()
                {
                    ui.ctx().copy_image(r.pages[self.page].image.clone());
                }
            }
        });
        let r = match &mut self.preview {
            Preview::Capture(sheet) => return sheet.ui(ui),
            Preview::Input(thumb) => {
                ui.weak("Input preview · the workbench recomputes the output when you open the project.");
                let area = ui.available_rect_before_wrap();
                thumb.show(ui, area);
                ui.allocate_rect(area, Sense::hover());
                return;
            }
            Preview::Description => return,
            Preview::Field(r) => r,
        };
        let page = &r.pages[self.page];
        ui.weak(page.hint);
        if r.size != [r.header.width as usize, r.header.height as usize] {
            ui.weak(format!(
                "{} × {} decimated preview · probes report the original sampled pixels.",
                r.size[0], r.size[1]
            ));
        }
        let texture = self.texture.get_or_insert_with(|| {
            ui.ctx().load_texture(
                "Optical preview",
                page.image.clone(),
                TextureOptions::NEAREST,
            )
        });
        let height = (ui.available_height() - 84.).max(24.);
        let size = vec2(r.size[0] as f32, r.size[1] as f32);
        let scale = (vec2(ui.available_width(), height) / size).min_elem();
        let (canvas, hit) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let image = Rect::from_center_size(canvas.center(), size * scale);
        ui.painter_at(canvas).image(
            texture.id(),
            image,
            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
            Color32::WHITE,
        );
        if let Some(pos) = hit
            .interact_pointer_pos()
            .or_else(|| hit.hover_pos())
            .filter(|p| image.contains(*p))
        {
            let point = (pos - image.min) / scale;
            let [x, y] = [point.x, point.y].map(|v| v as usize);
            self.sample = Some(y.min(r.size[1] - 1) * r.size[0] + x.min(r.size[0] - 1));
        }
        let index = self
            .sample
            .unwrap_or((r.size[1] / 2) * r.size[0] + r.size[0] / 2);
        let p = vec2(
            (index % r.size[0]) as f32 + 0.5,
            (index / r.size[0]) as f32 + 0.5,
        );
        ui.painter_at(canvas)
            .circle_stroke(image.min + p * scale, 4., (1., Color32::YELLOW));
        readout(ui, r, index, &mut self.band);
    }
}

fn readout(ui: &mut Ui, r: &Raster, index: usize, band: &mut Option<usize>) {
    let pixel = r.samples[index];
    let [x, y] = r.position(index);
    let h = &r.header;
    ui.horizontal_wrapped(|ui| {
        ui.monospace(format!("Pixel ({x}, {y})"));
        if let Some(dx) = h.pitch_mm {
            let origin = |n: u32| {
                if h.array.is_some() {
                    (f64::from(n) - 1.) * 0.5
                } else {
                    f64::from(n / 2)
                }
            };
            let [u, v] = [
                (x as f64 - origin(h.width)) * dx,
                (y as f64 - origin(h.height)) * dx,
            ];
            ui.monospace(format!("({u:+.5}, {v:+.5}) mm"));
        }
        if let Pixel::Photo(_) = pixel {
            for (key, title) in [
                (None, "Luma"),
                (Some(0), "R"),
                (Some(1), "G"),
                (Some(2), "B"),
            ] {
                ui.selectable_value(band, key, title);
            }
        }
    });
    let [i, q, u, v] = pixel.state(*band);
    if h.samples != Samples::Scalar64 {
        ui.monospace(format!("I {i:.6}    Q {q:+.6}    U {u:+.6}    V {v:+.6}"));
    }
    if let Pixel::Wave([s, p]) = pixel {
        let amplitude = |a: clip_optics::C| {
            if a.norm_sqr() > 0. {
                format!("|E| {:.5}  φ {:+.4} rad", a.norm(), a.arg())
            } else {
                "|E| 0  φ undefined".into()
            }
        };
        if h.samples == Samples::Jones64 {
            ui.monospace(format!("S {}    P {}", amplitude(s), amplitude(p)));
        } else {
            ui.monospace(format!("I {i:.6}   {}", amplitude(s)));
        }
    }
}

#[cfg(test)]
mod tests;
