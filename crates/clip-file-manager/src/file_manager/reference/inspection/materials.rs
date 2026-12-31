//! A single selected Wavefront material, using the strip's cancellable sphere renderer.
use super::{Inspector, Report, Ui, WorkbenchColors};
use crate::file_manager::{
    material_strip::{Library, Request, hex, tint},
    shelf::preview::{HoverRaster, Source},
};
use clip_file_formats::inspection::Row;
use egui::{RichText, vec2};
use little_clip_core::model3d::materials::Material;

pub(in crate::file_manager::reference) struct View {
    index: Report,
    library: Library,
    sphere: HoverRaster,
}

impl View {
    pub(in crate::file_manager::reference) fn new(library: &Library) -> Box<Self> {
        let mut index = Report::default();
        index.rows = library
            .iter()
            .map(|m| Row {
                name: m.name.chars().take(256).collect(),
                value: format!("{} · {:.0}% opacity", hex(m.diffuse), m.opacity * 100.),
                detail: String::new(),
                span: None,
            })
            .collect();
        Box::new(Self {
            index,
            library: library.clone(),
            sphere: HoverRaster::default(),
        })
    }

    pub(in crate::file_manager::reference) fn show(
        &mut self,
        ui: &mut Ui,
        inspector: &mut Inspector,
        note: &str,
        c: WorkbenchColors,
    ) {
        inspector.prepare_selection(&self.index);
        self.sphere.poll(ui.ctx());
        if !inspector.sidebar(ui, &self.index, "Materials", c) {
            return;
        }
        let Some(m) = self.library.get(inspector.selected) else {
            return;
        };
        let ready = self
            .sphere
            .request_with(uuid::Uuid::nil(), inspector.selected, 640, |_| {
                Source::Material(Request::Sphere {
                    material: m.clone(),
                    edge: 640,
                })
            });
        egui::Frame::new().inner_margin(12.).show(ui, |ui| {
            inspector.record_title(ui, &self.index);
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                let width = ui.available_width();
                let wide = width >= 520.;
                let edge = if wide { width - 225. } else { width }
                    .min(ui.available_height().max(220.))
                    .clamp(1., 640.);
                let layout = if wide {
                    egui::Layout::left_to_right(egui::Align::Min)
                } else {
                    egui::Layout::top_down(egui::Align::Min)
                };
                ui.with_layout(layout, |ui| {
                    ui.spacing_mut().item_spacing.x = 16.;
                    if let Some(texture) = ready.and_then(|r| r.texture.as_ref()) {
                        ui.image((texture.id(), vec2(edge, edge)));
                    } else {
                        ui.allocate_ui(vec2(edge, edge), |ui| {
                            ui.centered_and_justified(|ui| {
                                if let Some(result) = ready {
                                    ui.label(&result.data.detail);
                                } else {
                                    ui.spinner();
                                }
                            });
                        });
                    }
                    let w = if wide { width - edge - 16. } else { width };
                    ui.allocate_ui_with_layout(
                        vec2(w, 1.),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            properties(ui, m);
                            if !note.is_empty() {
                                ui.weak(note);
                            }
                            if let Some(r) = ready
                                && !r.data.text.is_empty()
                            {
                                ui.colored_label(c.warning, &r.data.text);
                            }
                        },
                    );
                });
            });
        });
    }
}

fn properties(ui: &mut Ui, m: &Material) {
    for (label, color) in [("Diffuse", m.diffuse), ("Specular", m.specular)] {
        ui.strong(label);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(32., 22.), egui::Sense::hover());
            ui.painter().rect_filled(rect, 3., tint(color));
            let value = hex(color);
            if ui
                .button(RichText::new(&value).monospace())
                .on_hover_text("Copy hex color")
                .clicked()
            {
                ui.ctx().copy_text(value);
            }
        });
        ui.add_space(6.);
    }
    egui::Grid::new("mtl-parameters").show(ui, |ui| {
        for (label, value) in [
            ("Shininess", format!("{:.2}", m.shininess)),
            ("Opacity", format!("{:.1}%", m.opacity * 100.)),
            ("Refractive index", format!("{:.3}", m.optical_density)),
        ] {
            ui.label(label);
            ui.monospace(value);
            ui.end_row();
        }
    });
    if !m.textures.is_empty() {
        ui.separator();
        ui.strong("Texture references");
        ui.weak("The sphere shows the base material without texture maps.");
        for texture in &m.textures {
            ui.label(format!(
                "{} · {}",
                texture.kind,
                texture.name.chars().take(256).collect::<String>()
            ));
        }
    }
}
