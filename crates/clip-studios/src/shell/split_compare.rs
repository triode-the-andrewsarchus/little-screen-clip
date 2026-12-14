//! Reusable before/after split slider comparison widget.
//!
//! Provides interactive comparison between original and processed textures
//! with draggable dividing knob, contrast divider stroke, texture UV partitioning,
//! and double-click center reset.

use crate::ui_ext::{CONTROL_HEIGHT, CanvasBadge, paint_split_handle_state};
use egui::{self, Color32, Pos2, Rect, Response, Stroke};
use little_clip_core::palette::AppPalette;

/// Reusable interactive before/after split comparison slider.
pub struct SplitCompareView<'a> {
    pub orig_tex: &'a egui::TextureHandle,
    pub proc_tex: Option<&'a egui::TextureHandle>,
    pub split_pos: &'a mut f32, // 0.0 ..= 1.0
    pub is_dragging: &'a mut bool,
    pub show_processing_badge: bool,
    pub processing_badge_id: Option<egui::Id>,
}

impl<'a> SplitCompareView<'a> {
    pub fn new(
        orig_tex: &'a egui::TextureHandle,
        proc_tex: Option<&'a egui::TextureHandle>,
        split_pos: &'a mut f32,
        is_dragging: &'a mut bool,
    ) -> Self {
        Self {
            orig_tex,
            proc_tex,
            split_pos,
            is_dragging,
            show_processing_badge: true,
            processing_badge_id: None,
        }
    }

    pub fn show_processing_badge(mut self, show: bool) -> Self {
        self.show_processing_badge = show;
        self
    }

    pub fn processing_badge_id(mut self, id: egui::Id) -> Self {
        self.processing_badge_id = Some(id);
        self
    }

    /// Paints the split comparison inside `img_rect` and handles dragging of the split knob.
    pub fn paint(
        self,
        ui: &mut egui::Ui,
        response: &Response,
        painter: &egui::Painter,
        img_rect: Rect,
        palette: &AppPalette,
    ) {
        let split = (*self.split_pos).clamp(0.02, 0.98);
        let split_x = img_rect.min.x + split * img_rect.width();

        // Left side: original image
        {
            let left_rect = Rect::from_min_max(img_rect.min, Pos2::new(split_x, img_rect.max.y));
            let left_uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(split, 1.0));
            let mut mesh = egui::Mesh::with_texture(self.orig_tex.id());
            mesh.add_rect_with_uv(left_rect, left_uv, Color32::WHITE);
            painter.add(egui::Shape::mesh(mesh));
        }

        // Right side: processed preview (or original if not ready)
        {
            let tex_id = self
                .proc_tex
                .map(|t| t.id())
                .unwrap_or_else(|| self.orig_tex.id());
            let right_rect = Rect::from_min_max(Pos2::new(split_x, img_rect.min.y), img_rect.max);
            let right_uv = Rect::from_min_max(Pos2::new(split, 0.0), Pos2::new(1.0, 1.0));
            let mut mesh = egui::Mesh::with_texture(tex_id);
            mesh.add_rect_with_uv(right_rect, right_uv, Color32::WHITE);
            painter.add(egui::Shape::mesh(mesh));
        }

        // Divider line (outer shadow + center light line)
        painter.line_segment(
            [
                Pos2::new(split_x, img_rect.min.y),
                Pos2::new(split_x, img_rect.max.y),
            ],
            Stroke::new(3.0_f32, Color32::from_black_alpha(150)),
        );
        painter.line_segment(
            [
                Pos2::new(split_x, img_rect.min.y),
                Pos2::new(split_x, img_rect.max.y),
            ],
            Stroke::new(1.5_f32, Color32::WHITE),
        );

        // Draggable knob
        let knob_center = Pos2::new(split_x, img_rect.center().y);
        let ptr_pos = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos());
        let approx_radius = CONTROL_HEIGHT * 0.5;
        let active_hover = crate::ui_ext::split_handle_hit_test(
            ptr_pos,
            img_rect,
            knob_center,
            approx_radius,
            CONTROL_HEIGHT / 2.0,
        );
        let knob_radius = paint_split_handle_state(
            painter,
            knob_center,
            active_hover || *self.is_dragging,
            palette,
        );

        // Processing badge when preview is not ready yet (debounced to avoid flashing on fast ops)
        let badge_id = self
            .processing_badge_id
            .unwrap_or_else(|| ui.scope_id().with("split_compare_processing"));
        if self.show_processing_badge
            && crate::ui_ext::debounced_busy(
                ui.ctx(),
                badge_id,
                self.proc_tex.is_none(),
                crate::ui_ext::LOADING_SHOW_DELAY_SECS,
            )
        {
            CanvasBadge {
                heading: "Processing…",
                value: None,
                accent: None,
            }
            .paint(
                painter,
                Pos2::new(img_rect.right() - 8.0, img_rect.top() + 8.0),
                egui::Align2::RIGHT_TOP,
                img_rect,
                160.0,
                palette,
            );
        }

        // Drag and click interaction
        let near_divider = crate::ui_ext::split_handle_hit_test(
            ptr_pos,
            img_rect,
            knob_center,
            knob_radius,
            CONTROL_HEIGHT / 2.0,
        );

        if near_divider || *self.is_dragging {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }

        if near_divider && response.drag_started() {
            *self.is_dragging = true;
        }

        if *self.is_dragging {
            if response.dragged()
                && let Some(pos) = ptr_pos
            {
                let norm = ((pos.x - img_rect.min.x) / img_rect.width()).clamp(0.02, 0.98);
                *self.split_pos = norm;
            }
            if response.drag_stopped() {
                *self.is_dragging = false;
            }
        }

        // Double click resets to 50/50
        if near_divider && response.double_clicked() {
            *self.split_pos = 0.5;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect_texts(output: &egui::FullOutput) -> Vec<String> {
        let mut texts = Vec::new();
        fn visit(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| visit(s, out)),
                _ => {}
            }
        }
        for clipped in &output.shapes {
            visit(&clipped.shape, &mut texts);
        }
        texts
    }

    #[test]
    fn split_compare_suppresses_processing_badge_when_disabled() {
        let ctx = egui::Context::default();
        let palette = AppPalette::default();
        let orig = ctx.load_texture(
            "split_orig",
            egui::ColorImage::filled([8, 8], Color32::GRAY),
            egui::TextureOptions::NEAREST,
        );
        let mut split = 0.5;
        let mut dragging = false;

        for time in [1.0, 1.5] {
            let output = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(320.0, 200.0))),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            let (rect, response) = ui
                                .allocate_exact_size(egui::vec2(240.0, 160.0), egui::Sense::drag());
                            let painter = ui.painter().clone();
                            SplitCompareView::new(&orig, None, &mut split, &mut dragging)
                                .show_processing_badge(false)
                                .paint(ui, &response, &painter, rect, &palette);
                        });
                    });
                },
            );
            let texts = collect_texts(&output);
            assert!(
                !texts.iter().any(|t| t == "Processing…"),
                "badge must not paint when disabled: {texts:?}"
            );
        }
    }

    #[test]
    fn split_compare_debounces_processing_badge_until_delay_elapses() {
        let ctx = egui::Context::default();
        let palette = AppPalette::default();
        let orig = ctx.load_texture(
            "split_orig_debounced",
            egui::ColorImage::filled([8, 8], Color32::GRAY),
            egui::TextureOptions::NEAREST,
        );
        let mut split = 0.5;
        let mut dragging = false;
        let badge_id = egui::Id::unique("split_debounce_id");

        let mut frame = |time: f64| -> Vec<String> {
            let output = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(320.0, 200.0))),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            let (rect, response) = ui
                                .allocate_exact_size(egui::vec2(240.0, 160.0), egui::Sense::drag());
                            let painter = ui.painter().clone();
                            SplitCompareView::new(&orig, None, &mut split, &mut dragging)
                                .processing_badge_id(badge_id)
                                .paint(ui, &response, &painter, rect, &palette);
                        });
                    });
                },
            );
            collect_texts(&output)
        };

        assert!(!frame(1.0).iter().any(|t| t == "Processing…"));
        assert!(!frame(1.1).iter().any(|t| t == "Processing…"));
        assert!(frame(1.25).iter().any(|t| t == "Processing…"));
    }
}
