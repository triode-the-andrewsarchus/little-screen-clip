//! Depth capture stays attached to one oriented emitting photo.

mod backend;

use super::{Bench, data::Import, preview::Source};
use crate::tools::{
    art::ToolExport,
    file_input::{choose_file, choose_files},
};
use backend::{Calibration, Output, Photo, Progress, Settings};
use clip_optics::depth::{Map, Units};
use egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions, Ui};
use std::{
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
};

#[derive(Clone, Copy, Default, PartialEq)]
enum View {
    #[default]
    Depth,
    Confidence,
    Photo,
}

struct Reference {
    id: TextureId,
    photo: Arc<Photo>,
    picture: TextureHandle,
}

#[derive(Clone)]
pub(super) struct Attachment {
    pub reference_size: [u32; 2],
    pub field: Arc<Map>,
}

struct Bound {
    source: TextureId,
    attachment: Attachment,
}

struct ResultView {
    field: Arc<Map>,
    depth: TextureHandle,
    confidence: TextureHandle,
    reports: Vec<backend::Status>,
    note: Option<String>,
    inferred: usize,
}

pub(super) struct Studio {
    pub open: bool,
    reference: Option<Reference>,
    views: Vec<Arc<Photo>>,
    additions: Import<Vec<Arc<Photo>>>,
    calibration_load: Import<Calibration>,
    job: Import<ResultView>,
    result: Option<ResultView>,
    progress: Progress,
    applied: Option<Bound>,
    pub revision: u64,
    calibration: Option<Calibration>,
    rectified: bool,
    focal: f64,
    baseline_view: usize,
    baseline_mm: f64,
    fill: bool,
    view: View,
    paths: String,
}

impl Default for Studio {
    fn default() -> Self {
        Self {
            open: false,
            reference: None,
            views: vec![],
            additions: Default::default(),
            calibration_load: Default::default(),
            job: Default::default(),
            result: None,
            progress: Default::default(),
            applied: None,
            revision: 0,
            calibration: None,
            rectified: false,
            focal: 0.,
            baseline_view: 1,
            baseline_mm: 0.,
            fill: true,
            view: View::Depth,
            paths: String::new(),
        }
    }
}

impl Studio {
    pub fn enter(&mut self, ctx: &Context, source: Source<'_>) {
        let id = source.depth_id();
        if self.reference.as_ref().is_none_or(|r| r.id != id) {
            self.views.clear();
            self.result = None;
            self.calibration = None;
            self.focal = 0.;
            self.baseline_mm = 0.;
            self.baseline_view = 1;
            self.rectified = false;
            self.paths.clear();
        }
        // A different transfer curve shares the shot's geometry but changes
        // both the displayed photograph and the values used for matching.
        if self
            .reference
            .as_ref()
            .is_none_or(|r| r.id != id || r.picture.id() != source.original.id())
        {
            let reference = Photo {
                name: source
                    .exposure
                    .map_or_else(|| "Active photograph".into(), |e| e.shot.name.clone()),
                pixels: source.full.clone(),
                size: source.radiance().size(),
                focal_35: None,
                radiance: source
                    .map
                    .cloned()
                    .map(backend::Radiance::Stokes)
                    .or_else(|| source.exposure.cloned().map(backend::Radiance::Original)),
                crop: source
                    .map
                    .and_then(|map| map.registration.as_ref())
                    .filter(|reg| {
                        reg.poses.first().is_some_and(|pose| {
                            pose.offset == [0.; 2] && pose.angle == 0. && pose.scale == 1.
                        })
                    })
                    .map(|reg| backend::Crop {
                        original: reg.original,
                        working: reg.working,
                        start: reg.start,
                    }),
            };
            self.reference = Some(Reference {
                id,
                photo: Arc::new(reference),
                picture: source.original.clone(),
            });
        }
        if self.result.is_none()
            && let Some(attachment) = self.attachment(id)
        {
            let field = attachment.field.clone();
            let ctx = ctx.clone();
            self.progress = Arc::new(std::sync::Mutex::new("Opening saved depth".into()));
            self.job.generate(move |_| {
                Ok(ResultView::new(
                    &ctx,
                    Output {
                        field,
                        views: vec![],
                        note: None,
                    },
                ))
            });
        }
        self.open = true;
    }

    pub fn attachment(&self, source: TextureId) -> Option<&Attachment> {
        self.applied
            .as_ref()
            .filter(|d| d.source == source)
            .map(|d| &d.attachment)
    }

    pub fn bind(&mut self, source: TextureId, attachment: Attachment) {
        self.revision = self.revision.wrapping_add(1);
        self.applied = Some(Bound { source, attachment });
    }

    pub fn detach(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.applied = None;
    }

    fn leave(&mut self) {
        self.open = false;
        self.additions = Import::default();
        self.calibration_load = Import::default();
        self.job = Import::default();
    }

    pub fn drop_file(&mut self, path: PathBuf) {
        if self.busy() {
            return;
        }
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            self.load_calibration(Some(path));
        } else {
            self.add(Some(vec![path]));
        }
    }

    fn busy(&self) -> bool {
        self.additions.busy() || self.job.busy() || self.calibration_load.busy()
    }

    fn add(&mut self, chosen: Option<Vec<PathBuf>>) {
        let remaining = backend::MAX_VIEWS - self.views.len();
        self.additions.select(move |cancel| {
            let paths = match chosen {
                Some(paths) => Some(paths),
                None => choose_files("Choose additional depth views", cancel)?,
            };
            let Some(paths) = paths else {
                return Ok(None);
            };
            if paths.len() > remaining {
                return Err(format!("Choose up to {remaining} more photographs."));
            }
            let mut views = Vec::with_capacity(paths.len());
            for p in paths {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                views.push(Arc::new(Photo::open(&p, cancel).map_err(|e| {
                    format!(
                        "{} · {e}",
                        p.file_name().unwrap_or_default().to_string_lossy()
                    )
                })?));
            }
            Ok(Some(views))
        });
    }

    fn load_calibration(&mut self, chosen: Option<PathBuf>) {
        self.calibration_load.select(move |cancel| {
            let path = match chosen {
                Some(path) => Some(path),
                None => choose_file(
                    &[
                        "--title=Load depth camera calibration",
                        "--file-filter=Calibration | *.json",
                    ],
                    cancel,
                )?,
            };
            path.map(|p| Calibration::open(&p)).transpose()
        });
    }

    fn run(&mut self, ctx: &Context) {
        let Some(reference) = &self.reference else {
            return;
        };
        let reference = reference.photo.clone();
        let views = self.views.clone();
        let settings = Settings {
            focal_35: (self.focal > 0.).then_some(self.focal),
            baseline_view: self.baseline_view,
            baseline_m: self.baseline_mm / 1000.,
            rectified: self.rectified,
            calibration: self.calibration.clone(),
            fill: self.fill,
        };
        let ctx = ctx.clone();
        self.progress = Arc::new(std::sync::Mutex::new("Preparing depth capture".into()));
        let progress = self.progress.clone();
        self.job.generate(move |cancel| {
            let output = backend::solve(&reference, &views, &settings, &progress, cancel)?;
            Ok(ResultView::new(&ctx, output))
        });
    }

    fn poll(&mut self, ctx: &Context) {
        if let Some(views) = self.additions.poll(ctx) {
            self.views.extend(views);
            if self.views.len() > 1 {
                self.rectified = false;
            }
            self.result = None;
        }
        if let Some(calibration) = self.calibration_load.poll(ctx) {
            self.calibration = Some(calibration);
            self.rectified = false;
            self.result = None;
        }
        if let Some(result) = self.job.poll(ctx) {
            self.result = Some(result);
            self.view = View::Depth;
        }
    }

    fn show(&mut self, ui: &mut Ui, height: f32, save: &mut ToolExport) -> bool {
        self.poll(ui.ctx());
        ui.horizontal_wrapped(|ui| {
            if super::back_to_bench(ui) {
                self.leave();
            }
            ui.heading("Depth capture");
        });
        let mut apply = false;
        crate::tools::layout::panes(ui, (height - 46.).max(220.), 395., |left, right| {
            egui::ScrollArea::vertical().show(left, |ui| self.controls(ui));
            apply = self.viewer(right, save);
        });
        apply
    }
}

impl Bench {
    pub(super) fn depth_menu(&mut self, ui: &mut Ui, photo: &super::super::photo::Photo) {
        let reference = self.capture.photo(photo).filter(|s| s.angular.is_none());
        let open = ui
            .add_enabled(reference.is_some(), egui::Button::new("Depth capture…"))
            .on_disabled_hover_text("Open a single reference photograph or Stokes map first.")
            .clicked();
        if let Some(reference) = reference {
            if open {
                self.depth_capture.enter(ui.ctx(), reference);
                ui.close();
            } else if self
                .depth_capture
                .attachment(reference.depth_id())
                .is_some()
                && ui.button("Remove captured depth").clicked()
            {
                self.depth_capture.detach();
                self.project.imaging.depth = false;
                self.preview.clear();
                ui.close();
            }
        }
    }

    pub(super) fn geometry_capture_editor(
        &mut self,
        ui: &mut Ui,
        h: f32,
        photo: &super::super::photo::Photo,
        save: &mut ToolExport,
    ) -> bool {
        if !self.depth_capture.open && !self.light_field.editing {
            return false;
        }
        self.quality.suspend();
        self.wave.suspend();
        if self.depth_capture.open {
            self.depth_editor(ui, h, photo, save);
        } else {
            self.light_field_editor(ui, h, save);
        }
        true
    }

    fn depth_editor(
        &mut self,
        ui: &mut Ui,
        h: f32,
        photo: &super::super::photo::Photo,
        save: &mut ToolExport,
    ) {
        let area = ui.available_rect_before_wrap();
        if self.depth_capture.show(ui, h, save)
            && let (Some(reference), Some(result)) =
                (&self.depth_capture.reference, &self.depth_capture.result)
        {
            let id = reference.id;
            let attachment = Attachment {
                reference_size: reference.photo.size,
                field: result.field.clone(),
            };
            self.depth_capture.job.error = self.apply_depth(photo, id, attachment).err();
        }
        if photo.hovering {
            crate::tools::file_input::drop_overlay(
                ui,
                area,
                "Drop another view or a camera calibration",
            );
        }
    }

    fn apply_depth(
        &mut self,
        photo: &super::super::photo::Photo,
        id: TextureId,
        attachment: Attachment,
    ) -> Result<(), String> {
        if self.capture.photo(photo).is_none_or(|s| s.depth_id() != id) {
            return Err(
                "The emitting photo changed. Reopen depth capture with the new reference.".into(),
            );
        }
        if !self.project.photo() {
            self.set_source(super::Emission::Photo);
            if !self.project.photo() {
                return Err(
                    "Make room for a photo emitter on the bench, then apply the depth again."
                        .into(),
                );
            }
        }
        self.depth_capture.bind(id, attachment);
        self.depth_capture.leave();
        self.project.imaging.depth = true;
        self.project.imaging.active = true;
        self.project.wave.active = false;
        self.preview.clear();
        Ok(())
    }
}

impl ResultView {
    fn new(ctx: &Context, output: Output) -> Self {
        use egui::{Color32 as C, lerp};
        let [w, h] = output.field.size();
        let wrap = |label, pixels| {
            ctx.load_texture(
                label,
                ColorImage {
                    size: [w as usize, h as usize],
                    source_size: egui::vec2(w as f32, h as f32),
                    pixels,
                },
                TextureOptions::NEAREST,
            )
        };
        let depth = wrap(
            "Reference depth",
            output
                .field
                .pixels()
                .iter()
                .map(|&[z, _]| {
                    if z <= 0. {
                        return C::from_gray(27);
                    }
                    let t = output.field.relief(z, 0.5);
                    C::from_rgb(
                        lerp(43. ..=250., t) as u8,
                        lerp(66. ..=189., t) as u8,
                        lerp(162. ..=83., t) as u8,
                    )
                })
                .collect(),
        );
        let confidence = wrap(
            "Depth confidence",
            output
                .field
                .pixels()
                .iter()
                .map(|&[z, c]| {
                    if z <= 0. {
                        C::from_gray(27)
                    } else if c <= 0. {
                        C::from_rgb(225, 155, 75)
                    } else {
                        C::from_rgb(31, lerp(75. ..=225., c) as u8, lerp(92. ..=195., c) as u8)
                    }
                })
                .collect(),
        );
        let inferred = output
            .field
            .pixels()
            .iter()
            .filter(|&&[z, c]| z > 0. && c == 0.)
            .count();
        Self {
            field: output.field,
            depth,
            confidence,
            reports: output.views,
            note: output.note,
            inferred,
        }
    }
}

mod ui;

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn changing_transfer_curve_refreshes_matching_pixels_but_keeps_camera_setup() {
        use super::super::capture::{Native, Shot, original::Original};
        let ctx = Context::default();
        let native = Native::Byte(image::RgbImage::from_pixel(64, 48, image::Rgb([128; 3])));
        let shot = Shot::from_project(&ctx, native, &false.into()).unwrap();
        let mut original = Original::prepare(&ctx, shot);
        let mut studio = Studio::default();
        studio.enter(&ctx, original.source());
        let first = studio.reference.as_ref().unwrap().picture.id();
        studio.baseline_mm = 67.;
        studio.leave();
        original.exposure.linear = true;
        studio.enter(&ctx, original.source());
        let reference = studio.reference.as_ref().unwrap();
        assert_ne!(reference.picture.id(), first);
        assert_eq!(reference.picture.id(), original.source().original.id());
        assert!(
            matches!(&reference.photo.radiance, Some(backend::Radiance::Original(e)) if e.linear)
        );
        assert_eq!(studio.baseline_mm, 67.);
    }

    #[test]
    fn measured_stokes_source_retains_radiance_when_depth_is_applied() {
        use super::super::capture::{
            ResultImage,
            original::Active,
            solve::{Map as StokesMap, Pixel},
        };
        use clip_optics::archive::Origin;
        let mut h =
            Harness::builder()
                .with_size(egui::vec2(1150., 740.))
                .build_ui_state(
                    |ui,
                     (bench, photo, save): &mut (
                        Bench,
                        super::super::super::photo::Photo,
                        ToolExport,
                    )| {
                        if bench.capture.active.is_none() {
                            bench.set_source(super::super::Emission::Collimated);
                            let map = StokesMap::new(
                                [64, 48],
                                vec![
                                    Pixel {
                                        i: [2., 1., 3.],
                                        q: [0.3; 3],
                                        ..Default::default()
                                    };
                                    64 * 48
                                ],
                                Origin::MeasuredLinear,
                            );
                            bench.capture.active =
                                Some(Active::Map(ResultImage::from_map(ui.ctx(), map, None)));
                            bench
                                .depth_capture
                                .enter(ui.ctx(), bench.capture.photo(photo).unwrap());
                            let field = Map::new(
                                [2, 2],
                                Units::Meters,
                                vec![[1.12, 0.9], [2.37, 0.8], [0., 0.], [1.83, 0.]],
                            )
                            .unwrap();
                            bench.depth_capture.result = Some(ResultView::new(
                                ui.ctx(),
                                Output {
                                    field: Arc::new(field),
                                    views: vec![],
                                    note: None,
                                },
                            ));
                        }
                        if bench.depth_capture.open {
                            bench.depth_editor(ui, 680., photo, save);
                        }
                    },
                    (Bench::default(), Default::default(), ToolExport::default()),
                );
        h.get_by_label("Confidence").click();
        h.run_steps(2);
        h.get_by_label("Use depth on bench").click();
        h.run_steps(2);
        let (bench, photo, _) = h.state();
        assert!(!bench.depth_capture.open);
        assert!(bench.project.photo());
        assert!(bench.project.imaging.active && bench.project.imaging.depth);
        let source = bench.capture.photo(photo).unwrap();
        let map = source.map.unwrap();
        assert_eq!(map.pixels[15].q, [0.3; 3]);
        assert_eq!(source.radiance().rgb(12, 12, false), [2., 1., 3.]);
        let depth = bench
            .depth_capture
            .attachment(source.original.id())
            .unwrap();
        assert_eq!(depth.reference_size, [64, 48]);
        assert_eq!(depth.field.pixels()[1], [2.37, 0.8]);
    }
}
