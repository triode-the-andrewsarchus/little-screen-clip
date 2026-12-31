//! Layer visibility belongs to the viewer session. Keep the saved composite
//! available for comparison, including documents with unavailable effects.
use super::{graph::Camera, *};
use clip_file_formats::inspection::design_layers::{Content, Stack};
use egui::{Painter, TextureHandle, TextureOptions, emath::TSTransform};

#[derive(Default)]
pub(super) struct State {
    camera: Camera,
    composite: bool,
    visible: Vec<Option<bool>>,
    textures: Vec<Option<TextureHandle>>,
    masks: Vec<Option<usize>>,
    checker: Option<TextureHandle>,
    drawable: usize,
    unavailable: usize,
}

impl Inspector {
    pub(super) fn layer_view(
        &mut self,
        ui: &mut Ui,
        ready: &Ready,
        doc: &Report,
        stack: &Stack,
        c: WorkbenchColors,
    ) {
        if self.layers.visible.is_empty() {
            self.layers.setup(stack, ready.texture.is_some());
        }
        self.sidebar(ui, doc, "Layers", c);
        egui::Frame::new().inner_margin(8.).show(ui, |ui| {
            self.record_title(ui, doc);
            self.layers
                .controls(ui, doc, stack, ready.texture.is_some());
            self.layers.paint(ui, stack, ready.texture.as_ref(), c);
        });
    }
}

impl State {
    fn setup(&mut self, stack: &Stack, saved: bool) {
        self.composite = !saved;
        self.textures.resize(stack.items.len(), None);
        self.masks.resize(stack.items.len(), None);
        self.drawable = 0;
        self.unavailable = 0;
        self.visible.clear();
        for (index, item) in stack.items.iter().enumerate() {
            match &item.content {
                Content::Unavailable => self.unavailable += 1,
                Content::Pixels(_) | Content::Text(_) => self.drawable += 1,
                Content::Mask(_) => {
                    if let Some(parent) = item.parent.and_then(|p| self.masks.get_mut(p)) {
                        *parent = Some(index);
                    }
                }
                Content::Group => {}
            }
            self.visible
                .push((!matches!(item.content, Content::Unavailable)).then_some(item.visible));
        }
    }

    pub(super) fn visibility(&mut self, ui: &mut Ui, i: usize, name: &str) {
        let Some(value) = self.visible.get_mut(i) else {
            return;
        };
        let Some(visible) = value else {
            ui.add_enabled(false, egui::Checkbox::without_text(&mut false))
                .on_disabled_hover_text("No separate layer pixels available");
            return;
        };
        let r = ui.add(egui::Checkbox::without_text(visible));
        let label = format!("Show {name}");
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *visible, &label));
        if r.changed() {
            self.composite = true;
        }
        r.on_hover_text(if *visible {
            format!("Hide {name}")
        } else {
            label
        });
    }

    fn controls(&mut self, ui: &mut Ui, doc: &Report, stack: &Stack, saved: bool) {
        ui.horizontal_wrapped(|ui| {
            if saved && self.drawable != 0 {
                ui.selectable_value(&mut self.composite, false, "Saved preview");
                ui.selectable_value(&mut self.composite, true, "Layer preview");
            }
            if self.drawable != 0 && ui.button("Reset visibility").clicked() {
                self.setup(stack, saved);
            }
            self.camera.tools(ui, false);
        });
        ui.horizontal_wrapped(|ui| {
            ui.weak(&doc.summary);
            if self.drawable == 0 {
                ui.weak("No separate layer pixels could be read.");
            } else if self.unavailable != 0 {
                ui.weak(format!(
                    "{} unavailable · layer preview is partial",
                    self.unavailable
                ));
            } else {
                ui.weak("Layer preview approximates text, blending and effects.");
            }
        });
    }

    fn paint(
        &mut self,
        ui: &mut Ui,
        stack: &Stack,
        saved: Option<&TextureHandle>,
        c: WorkbenchColors,
    ) {
        let (rect, response) = ui.allocate_exact_size(
            ui.available_size().max(vec2(1., 1.)),
            egui::Sense::click_and_drag(),
        );
        self.camera.navigate(ui, rect, &response);
        let bounds = Rect::from_min_size(egui::Pos2::ZERO, stack.size.into());
        let Some(t) = self.camera.transform(rect, bounds, None) else {
            return;
        };
        let canvas = t * bounds;
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 4., c.recessed);
        let p = p.with_clip_rect(canvas);
        if !p.clip_rect().is_positive() {
            return;
        }
        let checker = self.checker.get_or_insert_with(|| {
            let [a, b] = [Color32::from_gray(105), Color32::from_gray(122)];
            ui.ctx().load_texture(
                "Layer transparency",
                egui::ColorImage::new([2, 2], vec![a, b, b, a]),
                TextureOptions::NEAREST_REPEAT,
            )
        });
        let visible = p.clip_rect();
        p.image(
            checker.id(),
            visible,
            Rect::from_min_size(egui::Pos2::ZERO, visible.size() / 28.),
            Color32::WHITE,
        );
        if !self.composite
            && let Some(saved) = saved
        {
            p.image(
                saved.id(),
                canvas,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        } else {
            for i in (0..stack.items.len()).rev() {
                self.paint_layer(&p, stack, t, i);
            }
        }
    }

    fn paint_layer(&mut self, p: &Painter, stack: &Stack, t: TSTransform, i: usize) {
        let item = &stack.items[i];
        let [x, y, w, h] = item.bounds;
        let rect = t * Rect::from_min_size(pos2(x, y), vec2(w, h));
        if !rect.is_positive() || !rect.intersects(p.clip_rect()) {
            return;
        }
        let Some(alpha) = opacity(stack, &self.visible, i) else {
            return;
        };
        let tint = Color32::from_white_alpha((alpha * 255.).round() as u8);
        match &item.content {
            Content::Pixels(pixels) => {
                let mask = self.masks[i].filter(|&m| self.visible[m] == Some(true));
                let image = match mask.map(|m| &stack.items[m].content) {
                    Some(Content::Mask(masked)) => masked,
                    _ => pixels,
                };
                let texture = self.textures[mask.unwrap_or(i)].get_or_insert_with(|| {
                    super::super::upload_texture(
                        p.ctx(),
                        "Design layer",
                        image,
                        TextureOptions::LINEAR,
                    )
                });
                p.image(
                    texture.id(),
                    rect,
                    Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                    tint,
                );
            }
            Content::Text(text) => {
                let size = (rect.height() * 0.78)
                    .min(rect.width() * 1.5 / text.chars().count().max(1) as f32)
                    .clamp(1., 256.);
                p.with_clip_rect(rect).text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    text,
                    FontId::proportional(size),
                    Color32::from_gray(119).gamma_multiply(alpha),
                );
            }
            _ => {}
        }
    }
}

/// Limit parent traversal even for malformed cyclic layer trees.
fn opacity(stack: &Stack, visible: &[Option<bool>], mut index: usize) -> Option<f32> {
    let mut opacity = 1.;
    for _ in 0..64 {
        let item = stack.items.get(index)?;
        if *visible.get(index)? != Some(true) {
            return None;
        }
        opacity *= item.opacity;
        let Some(parent) = item.parent else {
            return Some(opacity);
        };
        index = parent;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use clip_file_formats::inspection::design_layers::Layer;

    #[test]
    fn layer_visibility_tracks_parents_and_reset_without_mutating_the_document() {
        let item = |content, parent| Layer {
            content,
            parent,
            bounds: [0., 0., 1., 1.],
            visible: true,
            opacity: 0.5,
        };
        let stack = Stack {
            size: [1., 1.],
            items: vec![
                item(Content::Group, None),
                item(Content::Text("top".into()), Some(0)),
                item(Content::Unavailable, None),
                item(Content::Group, Some(3)),
            ],
        };
        let mut state = State::default();
        state.setup(&stack, true);
        assert_eq!(opacity(&stack, &state.visible, 1), Some(0.25));
        assert_eq!(opacity(&stack, &state.visible, 3), None);
        state.visible[0] = Some(false);
        assert_eq!(opacity(&stack, &state.visible, 1), None);
        assert!(stack.items[0].visible);
        state.setup(&stack, true);
        assert_eq!(state.visible, [Some(true), Some(true), None, Some(true)]);
        assert!(!state.composite);
    }
}
