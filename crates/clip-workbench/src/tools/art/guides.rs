//! One frame gesture for desktop overlays and full-resolution photo crops.
use super::{
    input::Input,
    palette::{
        artwork::{Artwork, Reference},
        files::Files,
    },
};
use crate::tools::{history, layout};
use egui::{
    Color32, CursorIcon, Pos2, Rect, Sense, StrokeKind, Ui, emath::RectTransform, pos2,
    util::undoer::Undoer, vec2,
};

const MODES: [&str; 5] = [
    "Thirds",
    "Golden ratio",
    "Diagonals",
    "Center",
    "Safe areas",
];
const ASPECTS: [(&str, f32); 7] = [
    ("Free", 0.),
    ("1:1", 1.),
    ("3:2", 1.5),
    ("4:3", 4. / 3.),
    ("16:9", 16. / 9.),
    ("9:16", 9. / 16.),
    ("2.39:1", 2.39),
];
const UNIT: Rect = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));

#[derive(Default)]
pub(super) struct Studio {
    pub(super) image: Input,
    pub(super) style: Guides,
    frame: Option<Rect>,
    undo: Undoer<(Guides, Option<Rect>)>,
}
#[derive(Default, Clone, Copy, PartialEq)]
pub(super) struct Guides {
    mode: usize,
    aspect: usize,
}
impl Studio {
    pub(super) fn toolbar(&mut self, ui: &mut Ui, item: Option<&crate::ClipItem>) {
        if self.image.poll(ui, Reference::Cat) {
            self.frame = None;
            self.undo = Undoer::default();
        }
        self.image.controls(ui, item);
    }
    pub(super) fn preview(&mut self, ui: &mut Ui, export: &mut Files) {
        let Some(art) = &self.image.art else { return };
        let height = ui.available_height();
        layout::split(ui, height, 292., |panel, ui| {
            self.style.controls(panel);
            panel.add_space(4.);
            panel.horizontal_wrapped(|ui| {
                let mut state = (self.style, self.frame);
                history(ui, &mut self.undo, &mut state);
                (self.style, self.frame) = state;
                if ui
                    .add_enabled(self.frame.is_some(), egui::Button::new("Reset frame"))
                    .clicked()
                {
                    self.frame = None;
                }
            });
            let (surface, _) = ui.allocate_exact_size(
                vec2(ui.available_width(), (height - 2.).max(100.)),
                Sense::hover(),
            );
            let size = vec2(art.full.width() as f32, art.full.height() as f32);
            let image =
                Rect::from_center_size(surface.center(), size * (surface.size() / size).min_elem());
            ui.painter()
                .rect_filled(surface, 5., ui.visuals().extreme_bg_color);
            ui.painter()
                .image(art.original.id(), image, UNIT, Color32::WHITE);
            let normalized = self.style.frame_ui(ui, image, &mut self.frame);
            panel.add_space(8.);
            panel.separator();
            crop_output(panel, art, normalized, export);
            panel.add_space(8.);
            panel.weak("Drag a frame. Shift-drag to move it. Double-click to reset.");
        });
    }
}
fn crop_output(ui: &mut Ui, art: &Artwork, frame: Rect, export: &mut Files) {
    let [x, y, w, h] = pixels(frame, art.full.dimensions());
    ui.horizontal_wrapped(|ui| {
        ui.strong("Crop");
        let dimensions = format!("{w} × {h} px");
        crate::tools::view::copy(ui, &dimensions, &dimensions);
        ui.weak(format!("at {x}, {y}"));
    });
    let src = art.full.clone();
    export.png_export(ui, "crop.png", move |_| {
        Ok(image::imageops::crop_imm(&*src, x, y, w, h).to_image())
    });
    ui.weak("Original pixels without guides");
}
fn pixels(r: Rect, (width, height): (u32, u32)) -> [u32; 4] {
    let axis = |min: f32, max: f32, n: u32| {
        let round = |f: f32| (f * n as f32).round() as u32;
        // Rounding both endpoints independently changes the crop by a pixel during a pan.
        let length = round(max - min).clamp(1, n);
        (round(min).min(n - length), length)
    };
    let (x, w) = axis(r.left(), r.right(), width);
    let (y, h) = axis(r.top(), r.bottom(), height);
    [x, y, w, h]
}

impl Guides {
    pub(super) fn controls(&mut self, ui: &mut Ui) {
        ui.strong("Guides");
        ui.horizontal_wrapped(|ui| {
            for (i, name) in MODES.iter().enumerate() {
                ui.selectable_value(&mut self.mode, i, *name);
            }
        });
        ui.add_space(6.);
        ui.strong("Aspect ratio");
        ui.horizontal_wrapped(|ui| {
            for (i, (name, _)) in ASPECTS.iter().enumerate() {
                ui.selectable_value(&mut self.aspect, i, *name);
            }
        });
    }

    fn fit(&self, r: Rect) -> Rect {
        let ratio = ASPECTS[self.aspect].1;
        if ratio == 0. {
            return r;
        }
        let h = r.height().min(r.width() / ratio);
        Rect::from_center_size(r.center(), vec2(h * ratio, h))
    }
    pub(super) fn frame_ui(&self, ui: &Ui, area: Rect, frame: &mut Option<Rect>) -> Rect {
        let map = RectTransform::from_to(UNIT, area);
        let moving = ui.input(|i| i.modifiers.shift);
        let response = ui
            .interact(
                area,
                ui.scope_id().with("guide_frame"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(if moving {
                CursorIcon::Grab
            } else {
                CursorIcon::Crosshair
            });
        let current = || self.fit(map.transform_rect(frame.unwrap_or(UNIT)));
        if response.double_clicked() {
            *frame = None;
        } else if response.dragged() {
            if moving {
                let r = current().intersect(area);
                let delta = response
                    .drag_delta()
                    .clamp(area.min - r.min, area.max - r.max);
                *frame = Some(map.inverse().transform_rect(r.translate(delta)));
            } else if let Some((a, b)) =
                ui.input(|i| i.pointer.press_origin().zip(i.pointer.interact_pos()))
            {
                let r = Rect::from_two_pos(a, b).intersect(area);
                if r.size().min_elem() >= 8. {
                    *frame = Some(map.inverse().transform_rect(r));
                }
            }
        }
        let r = self
            .fit(map.transform_rect(frame.unwrap_or(UNIT)))
            .intersect(area);
        let p = ui.painter().with_clip_rect(area);
        for outside in [
            area.with_max_y(r.top()),
            area.with_min_y(r.bottom()),
            Rect::from_min_max(pos2(area.left(), r.top()), r.left_bottom()),
            Rect::from_min_max(r.right_top(), pos2(area.right(), r.bottom())),
        ] {
            p.rect_filled(outside, 0., Color32::from_black_alpha(152));
        }
        self.paint(&p, r);
        map.inverse().transform_rect(r)
    }
    fn paint(&self, p: &egui::Painter, r: Rect) {
        for (width, color) in [(3., Color32::from_black_alpha(160)), (1., Color32::WHITE)] {
            let stroke = (width, color);
            p.rect_stroke(r, 0., stroke, StrokeKind::Inside);
            if self.mode == 2 {
                p.line_segment([r.left_top(), r.right_bottom()], stroke);
                p.line_segment([r.left_bottom(), r.right_top()], stroke);
                continue;
            }
            let ratios: &[f32] = match self.mode {
                0 => &[1. / 3., 2. / 3.],
                1 => &[0.381966, 0.618034],
                3 => &[0.5],
                _ => &[0.05, 0.1],
            };
            for &t in ratios {
                if self.mode == 4 {
                    p.rect_stroke(r.shrink2(r.size() * t), 0., stroke, StrokeKind::Inside);
                } else {
                    p.vline(r.left() + t * r.width(), r.y_range(), stroke);
                    p.hline(r.x_range(), r.top() + t * r.height(), stroke);
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn widescreen_and_portrait_are_centered_in_source_pixels() {
        let area = Rect::from_min_size(pos2(36., 83.), vec2(400., 300.));
        let norm = RectTransform::from_to(area, UNIT);
        let mut guides = Guides { mode: 0, aspect: 4 };
        let crop = norm.transform_rect(guides.fit(area));
        assert_eq!(pixels(crop, (4000, 3000)), [0, 375, 4000, 2250]);
        guides.aspect = 5;
        let portrait = guides.fit(area);
        assert_eq!(portrait.center(), area.center());
        assert_eq!(portrait.size(), vec2(168.75, 300.));
    }
    #[test]
    fn panning_keeps_integer_crop_dimensions() {
        let r = Rect::from_min_size(pos2(0.123, 0.342), vec2(0.232, 0.537));
        let dims = (1137, 1823);
        for k in 0..45 {
            let moved = r.translate(vec2(k as f32 * 0.01, -(k as f32) * 0.003));
            assert_eq!(pixels(moved, dims)[2..], pixels(r, dims)[2..]);
        }
    }
    #[test]
    fn small_source_never_produces_empty_or_out_of_bounds_png() {
        let tiny = Rect::from_min_max(pos2(0.999, 0.999), pos2(1., 1.));
        assert_eq!(pixels(tiny, (17, 2)), [16, 1, 1, 1]);
        assert_eq!(pixels(UNIT, (2301, 507)), [0, 0, 2301, 507]);
    }
}
