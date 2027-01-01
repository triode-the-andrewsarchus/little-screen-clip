//! Asset viewers reuse only worker-produced samples. Controls select a slice
//! or channel, without touching the document from an egui frame.
mod font;
mod instruments;
mod profile;
mod texture;
mod wave;

use super::{Align2, Color32, FontId, Rect, Ui, WorkbenchColors, pos2, vec2};
use clip_file_formats::inspection::visual::{
    Asset, BitmapFont, ColorDiagram, Glyph, Kind, Profile, Texture,
};

#[derive(Default)]
pub(super) struct State {
    generation: u64,
    surface: texture::Selection,
    font: font::Specimen,
    reference: usize,
    position: f32,
    tonic: Option<f64>,
    row: usize,
}
impl State {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        selected: usize,
        asset: &Asset,
        height: f32,
        c: WorkbenchColors,
    ) -> Option<usize> {
        if self.generation != asset.generation {
            *self = Self {
                generation: asset.generation,
                ..Default::default()
            };
        }
        let external = (selected != self.row).then_some(selected);
        self.row = selected;
        let next = match &asset.kind {
            Kind::Texture(texture) => self.surface.show(ui, texture, height, c, external),
            Kind::Font(faces) => self.font.show_family(ui, faces, external, height, c),
            Kind::Pads(pads) => instruments::pads(ui, pads, height, c, selected),
            Kind::Scale(scale) => instruments::scale(
                ui,
                scale,
                height,
                c,
                selected,
                self.tonic.get_or_insert(440.),
            ),
            Kind::Metrics(widths) => font::metrics(ui, widths, height, c, selected),
            Kind::Waves(frames) => {
                if let Some(row) = external {
                    self.position = row.min(frames.len().saturating_sub(1)) as f32;
                }
                wave::show(ui, frames, &mut self.position, height, c);
                let index = self.position.round() as usize;
                (index != selected).then_some(index)
            }
            Kind::Profile(p) => {
                profile::show(ui, p, &mut self.reference, height, c);
                None
            }
        };
        // Ignore echoes from the row list so scrubbing between frames remains continuous.
        if let Some(row) = next {
            self.row = row;
        }
        next
    }
}

pub(super) fn strip(ui: &Ui, rect: Rect, asset: &Asset, doc: &super::Report, c: WorkbenchColors) {
    match &asset.kind {
        Kind::Texture(t) => texture::strip(ui, rect, t, c),
        Kind::Font(f) => {
            if let Some(first) = f.first() {
                font::strip(ui, rect, first, c)
            }
        }
        Kind::Pads(pads) => {
            instruments::pad_grid(ui, rect, pads, c, None, None);
        }
        Kind::Scale(scale) => {
            instruments::ruler(ui, rect, scale, c, None, None);
        }
        Kind::Metrics(widths) => font::bars(ui, rect, widths, c, None),
        Kind::Waves(frames) => wave::strip(ui, rect, frames, c),
        Kind::Profile(p) => profile::strip(ui, rect, p, doc, c),
    }
}

fn area(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_exact_size(
        vec2(ui.available_width().max(1.), height.max(1.)),
        egui::Sense::hover(),
    )
    .0
}
