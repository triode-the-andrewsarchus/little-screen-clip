//! A pool or swimlane is selected at its band or border. The body stays
//! available for child gestures, connectors, panning and drops.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Frame {
    Top(f32),
    Left(f32),
    Outline,
}

impl Frame {
    pub fn drawio(kind: Kind, style: &str) -> Option<Self> {
        match kind {
            Kind::Swimlane => {
                let px = style::mx(style, "startSize")
                    .and_then(|v| v.parse::<f32>().ok())
                    .filter(|v| v.is_finite())
                    .unwrap_or(23.)
                    .clamp(0., 512.);
                Some(if style::mx(style, "horizontal") == Some("0") {
                    Self::Left(px)
                } else {
                    Self::Top(px)
                })
            }
            Kind::Group => Some(Self::Outline),
            _ => None,
        }
    }

    pub fn bpmn(tag: &str, node: Node) -> Option<Self> {
        match tag {
            "participant" | "lane" if node.attribute("isHorizontal") == Some("false") => {
                Some(Self::Top(30.))
            }
            "participant" | "lane" => Some(Self::Left(30.)),
            "group" => Some(Self::Outline),
            "subProcess" => Some(Self::Top(24.)),
            _ => None,
        }
    }

    pub fn band(self, mut rect: Rect) -> Rect {
        match self {
            Self::Top(h) => rect.max.y = (rect.min.y + h).min(rect.max.y),
            Self::Left(w) => rect.max.x = (rect.min.x + w).min(rect.max.x),
            Self::Outline => return Rect::NOTHING,
        }
        rect
    }
}

impl Shape {
    pub(super) fn frame_hit(&self, pt: Pos2, k: f32) -> bool {
        let Some(frame) = self.frame else {
            return false;
        };
        let r = self.rect();
        if self.kind == Kind::Lifeline {
            return frame.band(r).contains(pt)
                || (r.y_range().contains(pt.y) && (pt.x - r.center().x).abs() <= 5. / k);
        }
        frame.band(r).contains(pt)
            || (r.expand(3. / k).contains(pt) && !r.shrink(5. / k).contains(pt))
    }

    pub(super) fn draw_frame(&self, sc: &Scene, bounds: Rect, hot: bool) {
        let Some(frame) = self.frame else { return };
        let r = sc.rect(bounds);
        let p = &sc.paint;
        let c = &sc.colors;
        let (fg, fill, mut stroke) = self.colors(c, hot);
        if matches!(frame, Frame::Outline) {
            stroke.color = if hot { c.accent } else { c.border };
            let path = [
                r.left_top(),
                r.right_top(),
                r.right_bottom(),
                r.left_bottom(),
                r.left_top(),
            ];
            p.extend(egui::Shape::dashed_line(&path, stroke, 7., 4.));
            return;
        }
        let band = sc.rect(frame.band(bounds));
        if self.kind == Kind::Lifeline {
            let ink = clip_ui::ui_ext::trace_ink(c.recessed, stroke.color);
            p.line_segment(
                [band.center_bottom(), r.center_bottom()],
                Stroke::new(stroke.width, ink),
            );
            p.rect(band, 2., fill, stroke, StrokeKind::Inside);
            clip_ui::ui_ext::fitted_line(
                Align2::CENTER_CENTER,
                p,
                band.shrink(2.),
                self.name(),
                13. * sc.scale(),
                fg,
            );
            return;
        }
        p.rect_filled(r, 3., c.panel);
        p.rect_filled(r, 3., fill.gamma_multiply(0.055));
        p.rect_filled(band, 2., fill);
        if self.paint.fill.is_none() {
            p.rect_filled(
                band,
                2.,
                c.accent.gamma_multiply(if hot { 0.21 } else { 0.09 }),
            );
        }
        p.rect_stroke(r, 3., stroke, StrokeKind::Inside);
        let edge = if matches!(frame, Frame::Left(_)) {
            [band.right_top(), band.right_bottom()]
        } else {
            [band.left_bottom(), band.right_bottom()]
        };
        p.line_segment(edge, stroke);
        if self.caption.value.is_empty() || band.width().min(band.height()) < 7. {
            return;
        }
        let text = short(self.name(), 44);
        let size = (14. * sc.scale()).clamp(10.5, 17.);
        let paint = p.with_clip_rect(p.clip_rect().intersect(band));
        if matches!(frame, Frame::Left(_)) {
            let galley = paint.layout_no_wrap(text, FontId::proportional(size), fg);
            let at = band.center() + vec2(-galley.size().y, galley.size().x) * 0.5;
            paint.add(
                egui::epaint::TextShape::new(at, galley, fg)
                    .with_angle(-std::f32::consts::FRAC_PI_2),
            );
        } else {
            paint.text(
                band.center(),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(size),
                fg,
            );
        }
    }
}
