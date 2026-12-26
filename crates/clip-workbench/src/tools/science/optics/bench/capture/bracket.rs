//! Bracket draft and the measurement/result handoff to the optical bench.

mod merge;

use super::{
    Native, Shot,
    original::Original,
    raster::{check_dimensions, preview_size},
    texture,
};
use crate::tools::{art::ToolExport, file_input::choose_files};
use egui::{Context, TextureHandle, Ui};
use image::{GrayImage, Rgb32FImage, Rgba, RgbaImage};
use little_clip_core::{
    file_source::{FileSource, read_file_snapshot_with_source},
    raw_image::{self, BracketInfo},
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use super::super::{data::Import, plate::Progress};

const MAX_PIXELS: u64 = 150_000_000;
const EXPORT: &str = "radiance.tiff";

struct Input {
    source: FileSource,
    name: String,
    info: BracketInfo,
    shutter: String,
    nd: f64,
}
impl Input {
    fn open(path: PathBuf) -> Result<Self, String> {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let (bytes, source) = read_file_snapshot_with_source(&path, raw_image::DEVELOP_MAX_BYTES)
            .map_err(|e| format!("{name} · {e}"))?;
        if !raw_image::is_raw_image_path(&path) && !raw_image::is_raw_image_bytes(&bytes) {
            return Err(format!("{name} · Choose an original camera RAW file."));
        }
        let info = raw_image::bracket_info(&bytes).map_err(|e| format!("{name} · {e}"))?;
        check_dimensions(info.size.into())?;
        let shutter = info.seconds.map_or_else(String::new, format_shutter);
        Ok(Self {
            source,
            name,
            info,
            shutter,
            nd: 0.,
        })
    }

    fn exposure_controls(&mut self, ui: &mut Ui) -> bool {
        ui.horizontal_wrapped(|ui| {
            ui.label("Shutter (s)");
            let shutter = ui.add(egui::TextEdit::singleline(&mut self.shutter).desired_width(85.).hint_text("1/125"));
            ui.label("ND");
            let nd = ui.add(egui::DragValue::new(&mut self.nd).range(0.0..=24.0).speed(0.1).suffix(" stops"))
                .on_hover_text("Filter attenuation for this frame. Leave at zero when the same filter was used throughout.");
            shutter.changed() || nd.changed()
        }).inner
    }

    fn effective_seconds(&self) -> Result<f64, String> {
        let parse = |s: &str| {
            s.trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && *n > 0.)
        };
        let time = if let Some((a, b)) = self.shutter.split_once('/') {
            parse(a).zip(parse(b)).map(|(a, b)| a / b)
        } else {
            parse(&self.shutter)
        };
        time.map(|s| s * 2_f64.powf(-self.nd))
            .filter(|t| t.is_finite() && (1e-9..=86_400.).contains(t))
            .ok_or_else(|| {
                format!(
                    "Enter a valid shutter time for {} (for example, 1/125).",
                    self.name
                )
            })
    }
}

fn format_shutter(time: f64) -> String {
    if time < 1. {
        let denominator = format!("{:.6}", time.recip());
        format!(
            "1/{}",
            denominator.trim_end_matches('0').trim_end_matches('.')
        )
    } else {
        time.to_string()
    }
}

#[derive(Default)]
pub(in super::super) struct Bracket {
    pub open: bool,
    inputs: Vec<Input>,
    paths: String,
    reference: Option<usize>,
    tripod: bool,
    adding: Import<Vec<Input>>,
    processing: Import<ResultPhoto>,
    progress: Arc<Progress>,
    result: Option<ResultPhoto>,
    show_quality: bool,
    preview_ev: f32,
    adjusted_preview: Option<TextureHandle>,
}

struct ResultPhoto {
    original: Original,
    quality: TextureHandle,
    flags: GrayImage,
    counts: [usize; 4],
    offsets: Vec<[f64; 2]>,
    scale: f64,
}

impl Bracket {
    pub fn leave(&mut self) {
        self.open = false;
        self.adding = Import::default();
        self.processing = Import::default();
    }

    pub fn apply_error(&mut self, message: String) {
        self.processing.error = Some(message);
    }

    pub fn drop_file(&mut self, path: PathBuf) {
        if !self.busy() {
            self.add(Some(vec![path]));
        }
    }

    fn busy(&self) -> bool {
        self.adding.busy() || self.processing.busy()
    }

    fn add(&mut self, paths: Option<Vec<PathBuf>>) {
        let limit = merge::LIMIT - self.inputs.len();
        self.adding.select(move |cancel| {
            let selected = match paths {
                Some(paths) => paths,
                None => {
                    let Some(paths) = choose_files("Choose RAW exposures", cancel)? else {
                        return Ok(None);
                    };
                    paths
                }
            };
            if selected.len() > limit {
                return Err(format!("Choose up to {limit} more exposure files."));
            }
            selected
                .into_iter()
                .map(|path| {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("Cancelled".into());
                    }
                    Input::open(path)
                })
                .collect::<Result<Vec<_>, _>>()
                .map(Some)
        });
    }

    fn start(&mut self, ctx: &Context) {
        self.processing.error = validate(&self.inputs)
            .map(|seconds| {
                let reference = self.reference.unwrap_or_else(|| median_index(&seconds));
                let progress = Arc::new(Progress::default());
                self.progress = progress.clone();
                let ctx = ctx.clone();
                let files = self
                    .inputs
                    .iter()
                    .map(|i| (i.source.clone(), i.name.clone()))
                    .collect::<Vec<_>>();
                let align = !self.tripod;
                let reference_name = self.inputs[reference].name.clone();
                self.processing.generate(move |cancel| {
                    progress.begin("Developing sensor exposures", files.len());
                    let mut frames = Vec::with_capacity(files.len());
                    for (source, name) in files {
                        if cancel.load(Ordering::Relaxed) {
                            return Err("Cancelled".into());
                        }
                        let (bytes, observed) = read_file_snapshot_with_source(
                            source.path(),
                            raw_image::DEVELOP_MAX_BYTES,
                        )
                        .map_err(|e| format!("{name} · {e}"))?;
                        if observed != source {
                            return Err(format!(
                                "{name} changed on disk. Remove it and add it again."
                            ));
                        }
                        let frame = raw_image::bracket_frame(&bytes, cancel)
                            .map_err(|e| format!("{name} · {e}"))?;
                        let size = frame.camera_rgb.dimensions();
                        check_dimensions(size)?;
                        if frames.first().is_some_and(|f: &raw_image::BracketFrame| {
                            f.camera_rgb.dimensions() != size
                        }) {
                            return Err("Use exposures with matching oriented dimensions.".into());
                        }
                        frames.push(frame);
                        progress.advance();
                    }
                    progress.begin("Aligning and merging radiance", 0);
                    let merged = merge::run(&frames, &seconds, reference, align, cancel)?;
                    drop(frames);
                    progress.begin("Preparing preview", 0);
                    ResultPhoto::prepare(&ctx, merged, &reference_name, cancel)
                });
            })
            .err();
    }

    pub fn show(&mut self, ui: &mut Ui, h: f32, save: &mut ToolExport) -> Option<Original> {
        if let Some(inputs) = self.adding.poll(ui.ctx()) {
            for input in inputs {
                if !self.inputs.iter().any(|old| old.source == input.source) {
                    self.inputs.push(input);
                    self.result = None;
                    self.processing.error = None;
                }
            }
        }
        if let Some(photo) = self.processing.poll(ui.ctx()) {
            self.result = Some(photo);
            self.show_quality = false;
            self.preview_ev = 0.;
            self.adjusted_preview = None;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Back to bench").clicked() {
                self.leave();
            }
            ui.heading("Merge RAW bracket");
        });
        let mut use_photo = None;
        crate::tools::layout::panes(ui, (h - 46.).max(200.), 380., |left, right| {
            egui::ScrollArea::vertical().show(left, |ui| self.settings(ui));
            if let Some(result) = &self.result {
                let choosing = !self.busy();
                ui_result(
                    right,
                    result,
                    &mut self.show_quality,
                    choosing,
                    save,
                    &mut use_photo,
                );
                self.result_image(right);
            } else {
                right.weak("Add RAW exposures to preview radiance and see where highlights were recovered or motion limited the merge.");
            }
        });
        use_photo
    }

    fn result_image(&mut self, ui: &mut Ui) {
        let Some(result) = &self.result else { return };
        let source = result.original.source();
        let shown = if self.show_quality {
            &result.quality
        } else {
            if ui
                .add(
                    egui::Slider::new(&mut self.preview_ev, -12.0..=6.0)
                        .text("Preview exposure")
                        .suffix(" EV"),
                )
                .changed()
            {
                let gain = self.preview_ev.exp2();
                let linear = result.original.exposure.shot.light(true);
                let preview = RgbaImage::from_fn(linear.width(), linear.height(), |x, y| {
                    let [r, g, b] = linear[(x, y)]
                        .0
                        .map(|v| egui::ecolor::gamma_u8_from_linear_f32(v * gain));
                    Rgba([r, g, b, 255])
                });
                self.adjusted_preview = Some(texture(ui.ctx(), &preview));
            }
            self.adjusted_preview.as_ref().unwrap_or(source.original)
        };
        let response = ui.add(egui::Image::new(shown).max_size(ui.available_size()));
        if self.show_quality
            && let Some(pointer) = response.hover_pos()
        {
            let uv = (pointer - response.rect.min) / response.rect.size();
            let (w, h) = result.flags.dimensions();
            let x = ((uv.x * w as f32) as u32).min(w - 1);
            let y = ((uv.y * h as f32) as u32).min(h - 1);
            let flags = result.flags[(x, y)].0[0];
            response.on_hover_ui(|ui| {
                ui.weak(format!("Pixel {x}, {y}"));
                if flags == 0 {
                    ui.label("No capture warning");
                }
                for (bit, name, _) in QUALITY {
                    if flags & bit != 0 {
                        ui.label(name);
                    }
                }
            });
        }
    }

    fn settings(&mut self, ui: &mut Ui) {
        ui.weak("Keep focus, aperture and ISO fixed. Vary shutter speed.");
        let edited = ui
            .add_enabled_ui(!self.busy(), |ui| {
                self.add_controls(ui);
                self.input_controls(ui)
            })
            .inner;
        if edited {
            self.result = None;
            self.processing.error = None;
        }
        ui.add_space(8.);
        if self.busy() {
            let (stage, done, total) = self.progress.read();
            if self.adding.busy() {
                ui.label("Opening RAW exposures…");
            } else if total > 0 {
                ui.add(
                    egui::ProgressBar::new(done as f32 / total as f32)
                        .text(format!("{stage} · {done} of {total}")),
                );
            } else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(stage);
                });
            }
            if ui.button("Cancel").clicked() {
                self.adding = Import::default();
                self.processing = Import::default();
            }
        } else if ui
            .add_enabled(!self.inputs.is_empty(), egui::Button::new("Merge radiance"))
            .clicked()
        {
            self.start(ui.ctx());
        }
        for error in [&self.adding.error, &self.processing.error]
            .into_iter()
            .flatten()
        {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }

    fn add_controls(&mut self, ui: &mut Ui) {
        if clip_studios::ui_ext::is_zenity_available() {
            if ui
                .add_enabled(
                    self.inputs.len() < merge::LIMIT,
                    egui::Button::new("Add RAW exposures…"),
                )
                .clicked()
            {
                self.add(None);
            }
            return;
        }
        ui.text_edit_multiline(&mut self.paths)
            .on_hover_text("One absolute RAW file path per line");
        if ui
            .add_enabled(
                !self.paths.trim().is_empty(),
                egui::Button::new("Add paths"),
            )
            .clicked()
        {
            let paths = self
                .paths
                .lines()
                .filter(|p| !p.trim().is_empty())
                .map(|p| PathBuf::from(p.trim()))
                .collect();
            self.add(Some(paths));
            self.paths.clear();
        }
    }

    fn input_controls(&mut self, ui: &mut Ui) -> bool {
        if self.inputs.is_empty() {
            ui.weak("You can also drop a RAW file here.");
            return false;
        }
        let mut edited = ui
            .checkbox(&mut self.tripod, "Frames already aligned")
            .changed();
        edited |= ui
            .radio_value(&mut self.reference, None, "Automatic reference")
            .changed();
        let mut removed = None;
        for (i, input) in self.inputs.iter_mut().enumerate() {
            ui.separator();
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    edited |= ui
                        .radio_value(&mut self.reference, Some(i), "Reference")
                        .changed();
                    if ui.small_button("Remove").clicked() {
                        removed = Some(i);
                    }
                });
                ui.add(egui::Label::new(&input.name).truncate())
                    .on_hover_text(&input.name);
                edited |= input.exposure_controls(ui);
            });
        }
        if let Some(i) = removed {
            self.inputs.remove(i);
            self.reference = self.reference.and_then(|r| match r.cmp(&i) {
                std::cmp::Ordering::Less => Some(r),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some(r - 1),
            });
        }
        edited || removed.is_some()
    }
}

fn median_index(seconds: &[f64]) -> usize {
    let mut order: Vec<_> = (0..seconds.len()).collect();
    order.sort_by(|&a, &b| seconds[a].total_cmp(&seconds[b]));
    order[order.len() / 2]
}

fn validate(inputs: &[Input]) -> Result<Vec<f64>, String> {
    let first = &inputs.first().ok_or("Add at least one RAW exposure.")?.info;
    if inputs
        .iter()
        .map(|i| i.info.size.map(u64::from).into_iter().product::<u64>())
        .sum::<u64>()
        > MAX_PIXELS
    {
        return Err("This bracket exceeds 150 megapixels total. Use fewer exposures.".into());
    }
    let iso = inputs.iter().find_map(|i| i.info.iso);
    let aperture = inputs.iter().find_map(|i| i.info.aperture);
    let focal_length = inputs.iter().find_map(|i| i.info.focal_length);
    let serial = inputs.iter().find_map(|i| i.info.serial.as_ref());
    for frame in inputs {
        let next = &frame.info;
        if next.camera != first.camera
            || next
                .serial
                .as_ref()
                .zip(serial)
                .is_some_and(|(a, b)| a != b)
            || next.size != first.size
        {
            return Err("Use matching full-resolution exposures from the same camera.".into());
        }
        let overlaps = |a: Option<f32>, b: Option<f32>| {
            a.zip(b)
                .is_none_or(|(a, b)| (a - b).abs() <= 0.01 * a.max(b))
        };
        if next.iso.zip(iso).is_some_and(|(a, b)| a != b)
            || !overlaps(next.aperture, aperture)
            || !overlaps(next.focal_length, focal_length)
            || next.flash
        {
            return Err(
                "A bracket must use the same ISO, aperture and focal length with the flash off."
                    .into(),
            );
        }
    }
    let seconds = inputs
        .iter()
        .map(Input::effective_seconds)
        .collect::<Result<Vec<_>, _>>()?;
    let range = seconds
        .iter()
        .copied()
        .fold([f64::INFINITY, 0.], |[lo, hi], v| [lo.min(v), hi.max(v)]);
    if range[1] / range[0] > 2_f64.powi(24) {
        return Err(
            "Check the shutter and ND settings. This bracket spans more than 24 stops.".into(),
        );
    }
    Ok(seconds)
}

const QUALITY: [(u8, &str, [u8; 3]); 4] = [
    (merge::RECOVERED, "Highlights recovered", [90, 213, 152]),
    (merge::MOTION, "Motion / disagreement", [255, 169, 84]),
    (merge::CLIPPED, "Clipped in result", [244, 89, 147]),
    (merge::DARK, "Low signal", [126, 158, 241]),
];

impl ResultPhoto {
    fn prepare(
        ctx: &Context,
        merged: merge::Merged,
        reference: &str,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let merge::Merged {
            rgb,
            flags,
            offsets,
            scale,
        } = merged;
        let shot = Shot::prepare(
            ctx,
            format!("RAW radiance · Reference {reference}"),
            Native::Float(Arc::new(rgb)),
            super::input::Recording::Camera,
            cancel,
        )?;
        shot.check_light(cancel)?;
        let [w, h] = shot.size;
        let [pw, ph] = preview_size([w, h]);
        let preview = RgbaImage::from_fn(pw, ph, |x, y| {
            let p = flags[(x * w / pw, y * h / ph)].0[0];
            let [r, g, b] = QUALITY
                .iter()
                .rev()
                .find(|(bit, _, _)| p & bit != 0)
                .map_or([45, 45, 45], |(_, _, c)| *c);
            Rgba([r, g, b, 255])
        });
        let mut counts = [0; 4];
        for row in flags.rows() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            for pixel in row {
                for (count, (bit, _, _)) in counts.iter_mut().zip(QUALITY) {
                    *count += usize::from(pixel.0[0] & bit != 0);
                }
            }
        }
        let mut original = Original::prepare(ctx, shot);
        original.title = "RAW radiance";
        Ok(Self {
            original,
            quality: texture(ctx, &preview),
            flags,
            counts,
            offsets,
            scale,
        })
    }
}

fn ui_result(
    ui: &mut Ui,
    result: &ResultPhoto,
    quality: &mut bool,
    ready: bool,
    save: &mut ToolExport,
    selected: &mut Option<Original>,
) {
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(ready, egui::Button::new("Use on bench"))
            .clicked()
        {
            *selected = Some(result.original.clone());
        }
        ui.separator();
        ui.selectable_value(quality, false, "Radiance");
        ui.selectable_value(quality, true, "Capture quality");
        let Native::Float(rgb) = &result.original.exposure.shot.native else {
            unreachable!()
        };
        let rgb: Arc<Rgb32FImage> = rgb.clone();
        save.stream_export(ui, EXPORT, EXPORT, move |out, _| {
            rgb.write_with_encoder(image::codecs::tiff::TiffEncoder::new(out))
                .map_err(|e| e.to_string())
        });
    });
    save.export_status(ui, &[EXPORT]);
    let (w, h) = result.flags.dimensions();
    let shift = result
        .offsets
        .iter()
        .map(|[x, y]| x.hypot(*y))
        .fold(0., f64::max);
    ui.weak(format!(
        "{w} × {h} · Relative to {} s · Largest alignment shift {shift:.1} px",
        format_shutter(result.scale)
    ))
    .on_hover_text(&result.original.exposure.shot.name);
    ui.horizontal_wrapped(|ui| {
        for ((_, name, [r, g, b]), count) in QUALITY.into_iter().zip(result.counts) {
            ui.label(
                egui::RichText::new(format!(
                    "{name} {:.2}%",
                    100. * count as f64 / f64::from(w * h)
                ))
                .color(egui::Color32::from_rgb(r, g, b)),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::science::optics::bench::Bench;
    use egui_kittest::{Harness, kittest::Queryable};
    use image::Rgb;

    #[test]
    fn applies_native_radiance_from_the_editor_to_the_full_field_bench() {
        let mut bench = Bench::default();
        bench.project.imaging.active = false;
        bench.capture.bracket.open = true;
        let mut exporter = ToolExport::default();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1080., 700.))
            .build_ui_state(
                move |ui, bench: &mut Bench| {
                    if !bench.capture.bracket.open {
                        return;
                    }
                    if bench.capture.bracket.result.is_none() {
                        bench.capture.bracket.result = Some(
                            ResultPhoto::prepare(
                                ui.ctx(),
                                merge::Merged {
                                    rgb: Rgb32FImage::from_pixel(80, 60, Rgb([3.5, 1.5, 0.25])),
                                    flags: GrayImage::new(80, 60),
                                    offsets: vec![[0.; 2]],
                                    scale: 0.1,
                                },
                                "reference.dng",
                                &false.into(),
                            )
                            .unwrap(),
                        );
                    }
                    if let Some(original) = bench.capture.bracket.show(ui, 620., &mut exporter) {
                        bench.apply_bracket(original);
                    }
                },
                bench,
            );
        harness.get_by_label("Capture quality").click();
        harness.run_steps(2);
        harness.get_by_label("Use on bench").click();
        harness.run_steps(2);
        let bench = harness.state();
        assert!(!bench.capture.bracket.open);
        assert!(bench.project.imaging.active);
        let source = bench.capture.source().unwrap();
        let rgb = source.radiance();
        assert_eq!(rgb.size(), [80, 60]);
        assert_eq!(rgb.rgb(25, 25, false), [3.5, 1.5, 0.25]);
    }
}
