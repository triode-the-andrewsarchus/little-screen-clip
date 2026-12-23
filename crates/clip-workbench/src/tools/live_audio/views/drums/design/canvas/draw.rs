use super::*;
use egui::{FontId, Painter, Shape};
use mw::Bore;

impl Map {
    fn trim(self, bore: &Bore) -> Vec<Pos2> {
        let n = (3.8 * (bore.extent() * self.radius).sqrt())
            .ceil()
            .min(160.) as usize;
        bore.vertices(n).map(|pt| self.screen(pt)).collect()
    }

    fn openings(
        self,
        p: &Painter,
        view: &View<'_>,
        focus: Selection,
        over: Option<usize>,
        bg: Color32,
    ) {
        let mut small = egui::Mesh::default();
        for (i, hole) in view.sheet.cuts.iter().enumerate() {
            let px = hole.bore.extent() * self.radius;
            let center = self.screen(hole.bore.center);
            if !p.clip_rect().expand(px + 2.).contains(center) {
                continue;
            }
            let marked = match focus {
                Selection::Layer(index) => matches!(hole.origin,Origin::Array(a,_) if a==index),
                Selection::Single(owner) => owner == hole.origin,
                _ => false,
            };
            let points = self.trim(&hole.bore);
            // Batch the tiny apertures of practice plates into one mesh.
            if px < 5. && !marked && over != Some(i) {
                let start = small.vertices.len() as u32;
                for (j, q) in points.into_iter().enumerate() {
                    small.colored_vertex(q, bg);
                    if j >= 2 {
                        small.add_triangle(start, start + j as u32 - 1, start + j as u32);
                    }
                }
                continue;
            }
            let edge = if over == Some(i) {
                (2., Color32::WHITE)
            } else if marked {
                (2., AQUA)
            } else {
                (1., Color32::from_white_alpha(110))
            };
            p.add(Shape::convex_polygon(points, bg, edge));
        }
        if !small.is_empty() {
            p.add(small);
        }
    }

    fn scale(self, p: &Painter, sheet: &Sheet, fg: Color32) {
        let px = self.radius / sheet.radius_mm;
        let span = [100., 50., 25., 10., 5., 2., 1., 0.5]
            .into_iter()
            .find(|&v| v * px <= 115.)
            .unwrap_or(0.2);
        let a = p.clip_rect().left_bottom() + vec2(14., -12.);
        let b = a + vec2(px * span, 0.);
        p.line_segment([a, b], (1., fg));
        for x in [a, b] {
            p.line_segment([x - vec2(0., 4.), x + vec2(0., 4.)], (1., fg));
        }
        p.text(
            a - vec2(0., 5.),
            Align2::LEFT_BOTTOM,
            format!("{span} mm"),
            FontId::monospace(12.),
            fg,
        );
    }
}

impl Editor {
    fn strike_marker(&self, ui: &Ui, p: &Painter, map: Map, view: &View<'_>) {
        let sheet = view.sheet;
        let age = (ui.input(|i| i.time) - view.last) as f32;
        if self.tool == Tool::Strike || age < 0.35 {
            let (r, a) = sheet.nearest(view.pointer.length(), view.pointer.angle());
            let pt = map.screen(mw::unit(a) * r);
            p.circle_stroke(pt, 6., (3., Color32::BLACK));
            p.circle_stroke(pt, 6., (1.6, Color32::WHITE));
            if age < 0.35 && view.last > 0. {
                p.circle_stroke(
                    pt,
                    10. + age * 85.,
                    (2., AQUA.gamma_multiply(1. - age / 0.35)),
                );
                ui.ctx().request_repaint();
            }
        }
    }

    pub(super) fn draw(
        &mut self,
        ui: &Ui,
        frame: Rect,
        map: Map,
        view: &View<'_>,
        cursor: Option<Pt>,
    ) {
        let p = ui.painter_at(frame);
        let bg = plot_bg(ui);
        p.rect_filled(frame, 7., bg);
        let sheet = view.sheet;
        let center = map.rect.center();
        let (tint, relighting) =
            self.surface
                .metal
                .texture(ui.ctx(), map.rect.width(), sheet, view.piece);
        let outline = || {
            sheet
                .outline
                .contour(224)
                .map(|q| map.screen(q))
                .collect::<Vec<_>>()
        };
        if let Some(id) = tint {
            p.image(
                id,
                map.rect,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                if relighting {
                    Color32::from_white_alpha(200)
                } else {
                    Color32::WHITE
                },
            );
            if relighting {
                p.text(
                    frame.left_top() + vec2(10., 8.),
                    Align2::LEFT_TOP,
                    "Relighting…",
                    FontId::proportional(11.5),
                    ui.visuals().weak_text_color(),
                );
            }
        } else {
            p.add(Shape::convex_polygon(
                outline(),
                Color32::from_rgb(174, 123, 64),
                egui::Stroke::NONE,
            ));
        }
        if map.modes
            && let Some(s) = view.solution
        {
            self.modes.paint(&p, map.rect, s, self.bottom);
        }
        p.add(Shape::closed_line(
            outline(),
            (1., Color32::from_white_alpha(140)),
        ));
        p.circle(
            center,
            map.radius * sheet.hub,
            bg,
            (1.2, Color32::from_white_alpha(155)),
        );
        if !map.modes
            && self.page == Page::Finish
            && (self.show_dents || matches!(self.tool, Tool::Hammer | Tool::Erase))
        {
            for mark in &sheet.marks {
                let center = map.screen(Pt::from(mark.center));
                if p.clip_rect().contains(center) {
                    let r = 0.5 * map.radius * mark.diameter_mm / sheet.radius_mm;
                    let ink = Color32::from_white_alpha(if self.show_dents { 126 } else { 61 });
                    p.circle_stroke(center, r, (1., ink));
                }
            }
        }
        let focus = if self.page == Page::Holes && self.tool != Tool::Strike {
            self.focus
        } else {
            Selection::None
        };
        let hovered = cursor.and_then(|pos| sheet.cut_at(pos));
        map.openings(&p, view, focus, hovered, bg);
        self.strike_marker(ui, &p, map, view);
        if let Some(q) = cursor {
            self.preview(&p, map, view, q, hovered);
        }
        map.scale(&p, sheet, ui.visuals().text_color());
    }

    fn preview(&self, p: &Painter, map: Map, view: &View<'_>, q: Pt, hovered: Option<usize>) {
        let sheet = view.sheet;
        let pt = map.screen(q);
        let status = |valid| {
            if valid {
                AQUA
            } else {
                Color32::from_rgb(253, 89, 71)
            }
        };
        let mut at = q;
        if self.tool == Tool::Hammer {
            let diameter = self
                .draft
                .as_ref()
                .map_or(12., |(face, _)| face.hammer.diameter_mm);
            let r = diameter * 0.5 * map.radius / sheet.radius_mm;
            p.circle(
                pt,
                r,
                Color32::from_black_alpha(60),
                (1.5, status(sheet.metal(q))),
            );
            p.circle_filled(pt, 1.5, Color32::WHITE);
        } else if self.tool == Tool::Punch && hovered.is_none() {
            let b = Cut {
                center: q.into(),
                tool: self.cutter,
            }
            .bore();
            let stroke = (2., status(sheet.clearance(&b, None).is_ok()));
            p.add(Shape::convex_polygon(
                map.trim(&b),
                Color32::from_black_alpha(160),
                stroke,
            ));
        } else if let Some(offset) = self.surface.drag
            && let Selection::Single(origin) = self.focus
            && let Some((i, hole)) = sheet
                .cuts
                .iter()
                .enumerate()
                .find(|(_, item)| item.origin == origin)
        {
            at = q + offset;
            let b = Cut {
                center: at.into(),
                ..hole.cut
            }
            .bore();
            p.add(Shape::closed_line(
                map.trim(&b),
                (2., status(sheet.clearance(&b, Some(i)).is_ok())),
            ));
        }
        if at.norm() > 1.025 {
            return;
        }
        let text = if self.tool == Tool::Strike {
            let (r, a) = sheet.nearest(at.norm(), at.y.atan2(at.x));
            format!(
                "{}   {:.1} mm   {:.1}°",
                stage::zone(self.slot, r, view.piece),
                r * sheet.radius_mm,
                a.to_degrees()
            )
        } else {
            format!(
                "X {:+.1}    Y {:+.1} mm",
                at.x * sheet.radius_mm,
                at.y * sheet.radius_mm
            )
        };
        let g = p.layout_no_wrap(text, FontId::monospace(13.), Color32::WHITE);
        let rect = Rect::from_min_size(
            p.clip_rect().left_top() + Vec2::splat(9.),
            g.size() + vec2(14., 8.),
        );
        p.rect_filled(rect, 4., Color32::from_black_alpha(190));
        p.galley(rect.min + vec2(7., 4.), g, Color32::WHITE);
    }
}
