//! A second representation of the same node and relationship selections.
use super::*;

impl Board {
    pub fn graph(
        &mut self,
        ui: &mut Ui,
        view: &mut View,
        height: f32,
        p: &AppPalette,
    ) -> Option<Gesture> {
        if !view.matrix {
            return self.show(ui, view, height, p);
        }
        self.cancel();
        egui::ScrollArea::both()
            .id_salt("matrix")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| self.matrix(ui, p))
            .inner
    }
    fn matrix(&self, ui: &mut Ui, p: &AppPalette) -> Option<Gesture> {
        ui.small("From row → to column     ·     Click an empty cell to link or a dot to inspect");
        // Non-linkable layout headings follow the node cards.
        let n = self.cards.iter().take_while(|c| !c.section).count();
        let size = 32.;
        let width = 166.;
        let (rect, response) = ui.allocate_exact_size(
            vec2(width + size * n as f32, size * (n + 1) as f32),
            Sense::click(),
        );
        let accent = crate::hex_to_c32(&p.harmonies.base);
        let paint = ui.painter_at(rect);
        let fg = ui.visuals().text_color();
        let mut occupied = vec![None; n * n];
        for (k, e) in self.wires.iter().enumerate() {
            occupied[e.from.node * n + e.to.node] = Some(k);
        }

        let hovered = response.hover_pos();
        for (i, node) in self.cards.iter().take(n).enumerate() {
            let y = rect.top() + (i as f32 + 1.5) * size;
            let x = rect.left() + width + (i as f32 + 0.5) * size;
            let active = hovered
                .is_some_and(|pt| (pt.y - y).abs() < size * 0.5 || (pt.x - x).abs() < size * 0.5);
            let ink = if active { accent } else { fg };
            paint.text(
                pos2(x, rect.top() + size / 2.),
                Align2::CENTER_CENTER,
                i + 1,
                FontId::monospace(13.),
                ink,
            );
            paint.text(
                pos2(rect.left() + 4., y),
                Align2::LEFT_CENTER,
                format!("{:02}   {}", i + 1, short(&node.title, 16)),
                FontId::proportional(14.),
                ink,
            );
            for j in 0..n {
                let center = pos2(rect.left() + width + (j as f32 + 0.5) * size, y);
                let cell = Rect::from_center_size(center, vec2(size - 3., size - 3.));
                if !ui.is_rect_visible(cell) {
                    continue;
                }
                let entry = occupied[i * n + j];
                let hover = hovered.is_some_and(|pt| cell.contains(pt));
                draw_cell(
                    &paint,
                    ui.visuals(),
                    cell,
                    hover,
                    i == j,
                    entry.map(|k| self.selected == Some(Pick::Link(k))),
                    accent,
                );
                if hover && (i != j || entry.is_some()) {
                    response
                        .clone()
                        .on_hover_text(format!("{} → {}", node.title, self.cards[j].title));
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    if response.clicked() {
                        response.request_focus();
                        return Some(match entry {
                            Some(k) => Gesture::Select(Some(Pick::Link(k))),
                            None => Gesture::Join(i.into(), j.into()),
                        });
                    }
                }
            }
        }
        None
    }
}

fn draw_cell(
    paint: &egui::Painter,
    visuals: &egui::Visuals,
    cell: Rect,
    hover: bool,
    diagonal: bool,
    entry: Option<bool>,
    accent: egui::Color32,
) {
    let center = cell.center();
    let fg = visuals.text_color();
    let fill = if hover {
        visuals.widgets.hovered.bg_fill
    } else {
        visuals.faint_bg_color
    };
    paint.rect_filled(cell, 4., fill);
    if let Some(selected) = entry {
        paint.circle_filled(center, 6., accent);
        if selected {
            paint.rect_stroke(cell, 4., Stroke::new(2., accent), StrokeKind::Inside);
        }
    } else if diagonal {
        paint.line_segment(
            [center - vec2(4., 4.), center + vec2(4., 4.)],
            Stroke::new(1., fg),
        );
    } else if hover {
        paint.text(
            center,
            Align2::CENTER_CENTER,
            "+",
            FontId::proportional(18.),
            fg,
        );
    }
}
