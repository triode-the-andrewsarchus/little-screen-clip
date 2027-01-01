//! A single voxel cursor drives the linked sections. Source pixels are
//! immutable. Only the affected planes and the current projection are queued.
mod sections;
#[cfg(test)]
mod tests;

use super::{Color32, Rect, Ui, pos2, refinement::Frame, vec2};
use clip_file_formats::inspection::medical::{Display, Plane, Projection, Study, Volume, Window};
use egui::{ComboBox, Slider};
use std::sync::{Arc, Weak};

#[derive(Default)]
pub(super) struct State {
    source: Weak<Study>,
    series: usize,
    view: Option<Explorer>,
}

struct Explorer {
    point: [usize; 3],
    display: Display,
    camera: Projection,
    slices: [Frame<(usize, Display)>; 3],
    projection: Frame<(Projection, Display, usize)>,
    expanded: Option<usize>,
    crosshair: bool,
    wheel: [f32; 3],
}

impl State {
    pub(super) fn show(&mut self, ui: &mut Ui, study: &Arc<Study>) {
        if !self.source.ptr_eq(&Arc::downgrade(study)) {
            *self = Self {
                source: Arc::downgrade(study),
                ..Self::default()
            };
        }
        if study.volumes.is_empty() {
            ui.weak("No image data");
            return;
        }
        let was = self.series;
        ui.horizontal_wrapped(|ui| {
            if study.volumes.len() > 1 {
                ComboBox::from_id_salt("series")
                    .selected_text(format!(
                        "Series {} of {}",
                        self.series + 1,
                        study.volumes.len()
                    ))
                    .show_ui(ui, |ui| {
                        for (i, v) in study.volumes.iter().enumerate() {
                            ui.selectable_value(
                                &mut self.series,
                                i,
                                format!("{}   {} · {}", i + 1, v.label, v.dimensions()),
                            );
                        }
                    });
            }
            let v = &study.volumes[self.series];
            ui.strong(&v.label);
            ui.label(v.dimensions());
            if study.partial {
                ui.weak("Partial collection");
            }
            if let Some(notice) = v.notice {
                ui.weak(notice);
            }
            if let Some(mask) = &v.mask {
                let opacity = self.view.as_ref().map_or(60, |view| view.display.opacity);
                let status = if opacity == 0 { "Mask hidden" } else { "Mask" };
                ui.add_sized(
                    [ui.available_width().min(260.), ui.spacing().interact_size.y],
                    egui::Label::new(format!("{status} · {}", mask.name)).truncate(),
                )
                .on_hover_text(&mask.name);
            }
            ui.weak("For visual inspection only");
        });
        if self.series != was {
            self.view = None;
        }
        let volume = &study.volumes[self.series];
        let view = self.view.get_or_insert_with(|| Explorer::new(volume));
        let (tools, area) = super::panes(ui);
        if !area.is_positive() || !tools.is_positive() {
            return;
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(tools), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(tools));
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    view.controls(ui, volume);
                });
        });
        view.sections(ui, area, study, self.series);
    }
}

impl Explorer {
    fn new(v: &Volume) -> Self {
        Self {
            point: v.start,
            display: v.initial(),
            camera: Projection::default(),
            expanded: None,
            slices: std::array::from_fn(|_| Frame::live()),
            projection: Frame::live(),
            crosshair: v.single_plane().is_none(),
            wheel: [0.; 3],
        }
    }

    fn controls(&mut self, ui: &mut Ui, v: &Volume) {
        ui.spacing_mut().slider_width = (ui.available_width() - 103.).clamp(60., 152.);
        ui.spacing_mut().interact_size.y = 20.;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Reset").clicked() {
                *self = Self::new(v);
            }
            if self.expanded.is_some() && ui.button("All planes").clicked() {
                self.expanded = None;
            }
            ui.checkbox(&mut self.crosshair, "Crosshair");
        });
        if v.frames > 1 {
            ui.strong(format!(
                "Frame {} / {}",
                v.source_frame(self.display.frame) + 1,
                v.original_frames
            ));
            ui.add(Slider::new(&mut self.display.frame, 0..=v.frames - 1).show_value(false));
        }
        self.probe(ui, v);
        if let Some(mask) = &v.mask {
            ui.separator();
            self.layer(ui, mask);
        }
        if !v.color() {
            ui.separator();
            self.tones(ui, v);
        }
        if v.single_plane().is_none() {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.strong("3D");
                ui.checkbox(&mut self.camera.maximum, "Maximum intensity")
                    .on_hover_text("Keep the brightest sample on each ray");
                if ui.button("Fit").clicked() {
                    self.camera.zoom = 1.;
                }
            });
            if !self.display.labels {
                ui.add(Slider::new(&mut self.camera.cutoff, 0.0..=0.99).text("Cutoff"));
            }
            ui.weak("Drag to rotate. Scroll the 3D view to zoom. Double-click any pane to expand or restore it.");
        }
    }

    fn probe(&mut self, ui: &mut Ui, v: &Volume) {
        ui.separator();
        let [x, y, z] = v.grid.original_point(self.point);
        ui.strong(format!("Voxel  {x}, {y}, {z}"));
        let frame = self.display.frame;
        if let Some([r, g, b]) = v.color_at(self.point, frame) {
            ui.monospace(format!("RGB  {r}  {g}  {b}"));
        } else if let Some(value) = v.value(self.point, frame) {
            ui.monospace(format!("Value  {value}"));
        } else {
            ui.weak("No finite value");
        }
        let unit = if v.grid.mm { "mm" } else { "units" };
        if v.grid.anatomical {
            let [r, a, s] = v.grid.position(self.point);
            ui.label(format!("RAS  {r:.2}, {a:.2}, {s:.2} {unit}"))
                .on_hover_text("Right, anterior, superior");
        }
        ui.weak(format!("Spacing  {}", v.spacing()));
        if v.grid.oblique {
            ui.weak("Oblique grid · closest axis names");
        }
        if v.grid.original != v.grid.size || v.frames < v.original_frames {
            let [w, h, d] = v.grid.size;
            ui.weak(format!(
                "Sampled  {w} × {h} × {d} · {}",
                super::counted(v.frames as u64, "frame")
            ));
        }
        if v.single_plane().is_none() {
            for (i, label) in ["X", "Y", "Z"].iter().enumerate() {
                ui.add(Slider::new(&mut self.point[i], 0..=v.grid.size[i] - 1).text(*label));
            }
            ui.weak("Drag to move the crosshair. Scroll a plane to step through slices.");
        } else {
            ui.weak("Click or drag to inspect a pixel.");
        }
    }

    fn layer(&mut self, ui: &mut Ui, mask: &clip_file_formats::inspection::medical::Mask) {
        let style = &mut self.display;
        let current = mask.at(self.point);
        ui.horizontal_wrapped(|ui| {
            ui.strong("Segmentation").on_hover_text(&mask.name);
            if let Some(region) = current {
                if ui.small_button(format!("Isolate {region}")).clicked() {
                    style.region = region;
                    if style.opacity == 0 {
                        style.opacity = 60;
                    }
                }
            } else {
                ui.weak("Background");
            }
        });
        ui.horizontal_wrapped(|ui| {
            let selected = if style.region == 0 {
                format!("All regions ({})", mask.regions.len())
            } else {
                format!("Region {}", style.region)
            };
            ComboBox::from_id_salt("region-label")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut style.region, 0, "All regions");
                    for &id in &mask.regions {
                        ui.selectable_value(&mut style.region, id, format!("Region {id}"));
                    }
                });
            let mut shown = style.opacity > 0;
            if ui.checkbox(&mut shown, "Show").changed() {
                style.opacity = if shown { 60 } else { 0 };
            }
        });
        ui.add(
            Slider::new(&mut style.opacity, 0..=100)
                .suffix("%")
                .text("Opacity"),
        );
    }

    fn tones(&mut self, ui: &mut Ui, v: &Volume) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Intensity");
            ui.checkbox(&mut self.display.labels, "Label colors")
                .on_hover_text(
                    "Display integer regions in distinct colors, with zero as the background",
                );
        });
        if self.display.labels {
            return;
        }
        let [min, max] = v.range;
        ui.weak(format!("Range  {min} to {max}"));
        let w = self.display.window;
        let mut center = w.low * 0.5 + w.high * 0.5;
        let mut width = w.high - w.low;
        let low = min.min(v.window.low);
        let high = max.max(v.window.high);
        let span = high - low;
        if span.is_finite() && span > 0. {
            let level = ui.add(Slider::new(&mut center, low..=high).text("Level"));
            let size = ui.add(Slider::new(&mut width, 0.0..=span).text("Width"));
            if level.changed() || size.changed() {
                self.display.window = Window {
                    low: center - width / 2.,
                    high: center + width / 2.,
                };
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.display.invert, "Invert");
            if ui.button("Auto").clicked() {
                self.display.window = v.window;
            }
            if min < max && ui.button("Full range").clicked() {
                self.display.window = Window {
                    low: min,
                    high: max,
                };
            }
        });
    }
}
